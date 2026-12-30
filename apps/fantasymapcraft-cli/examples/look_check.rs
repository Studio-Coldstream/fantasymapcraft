//! The P1 look check (plan §3.1, end of wave 4): static CPU renders (PNG) and SVGs of the three
//! development brushes and the water line, for the owner to judge the look.
//!
//! ```text
//! mkdir -p target/look-check
//! cargo run --release -p fantasymapcraft-cli --example look_check -- target/look-check
//! ```
//!
//! Writes, into the folder given (which must exist):
//!
//! - `solid-rough.png`, `.svg`: Solid-rough marks (a wave, a loop, a quick zigzag, a slow line
//!   pressing harder along it);
//! - `dry.png`, `.svg`: the same strokes with Dry as the development pack has it, and a Dry
//!   stroke erased across;
//! - `dry-variant.png`, `.svg`: the same with a Dry of this file's (32 lattice cells across, a
//!   weaker tooth, no run-dry, levels at 0.25 and 0.45), for comparison: Dry as tabled is nearly
//!   untextured at 10 cells across and runs dry within a few hundred map units (P1 plan §2.2);
//! - `land-rough.png`, `.svg`: an island of Land-rough strokes (a spiral that leaves a lake, a
//!   cape) with a bay cut by an erasing stroke and two islets, all with their water line;
//! - `all.png`, `.svg`: the three together on one map;
//! - `*-closeup.png`: each of those at four times the scale, over a small area.
//!
//! The strokes are synthetic (seeded curves, not recorded hands), drawn at a draw scale of 1 (one
//! map unit per screen pixel), so the brushes' pixel sizes are map units here; the PNGs are at
//! 3 pixels per map unit, the close-ups at 12. The brushes are the built-in development pack's
//! (`engine::looks`); the look is this file's, with ink colours and the plan's water line
//! (1.5 map units out, 0.15 wide). Paper is a fresh, plain sheet as `paper` makes it, its edge
//! trimmed and the map clipped to it. Every notice the display list reports is printed.

use std::process::ExitCode;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::io::{IoRefusal, Name, Sink, write_durable};
use fantasymapcraft_base::{Explain, Limits, MapId, Mu, Seed};
use fantasymapcraft_brush::BodyBudget;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Entry, Knot, Mode, Outline, Overrides, Painted, Part, Ribbon};
use fantasymapcraft_derive::{Brushes, Budget, CancelToken, Lod, NoProgress, Partition, Target, TargetKind, View, ViewId, Work, build_painted_list};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, Folds, Map, MapKind, MapMeta, ObjectContent, PackItemRef, PaintedKind, PaperParams, PaperSheet, Payload, RefId,
};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect};
use fantasymapcraft_pack::{Look, Pack, PackLimits, read_look};
use fantasymapcraft_platform::fs::NativeDir;
use fantasymapcraft_region::{Lod as EdgeLod, apply_ribbon};

const Q: f64 = 1024.0;
/// Pixels per map unit of the whole renders and of the close-ups.
const SCALE: f64 = 3.0;
const CLOSE: f64 = 12.0;

const LOOK: &str = r##"
id = "look-check"
name = "Look check"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"
ink = "#3b2f22"
water_line = { distance = 1.5, width = 0.15 }

[styles."world.water"]
fill = "#9fb8b0"
ink = "#3d6470"
"##;

const VARIANT_MANIFEST: &str = r#"
format = 1
id = "look-check"
version = 1
name = "Look check variants"
licence = "MIT OR Apache-2.0"
modes = ["world"]
"#;

const DRY_VARIANT: &str = r#"
format = 1
id = "dry-variant"
version = 1
name = "Dry, variant (look check)"
kind = "mark"
compose = "layer"

[hand.mouse]
speed_to_pressure = { points = [[0.0, 1.0], [0.3, 0.7], [1.0, 0.45]] }
taper_in = { px = 24.0 }
taper_out = { px = 24.0 }

[[dynamics]]
input = "pressure"
output = "size"
curve = { points = [[0.0, 0.5], [1.0, 1.0]] }

[[dynamics]]
input = "pressure"
output = "load"
curve = { points = [[0.0, 0.4], [1.0, 1.0]] }

[body]
nib = "round"
size = { px = 14.0 }
min_size_ratio = 0.4
end_taper = { length = { px = 20.0 } }

[[edge]]
rough = { amp = { px = 0.5 }, scale = { px = 4.0 }, octaves = 2, style = "smooth" }

[lattice]
cells_across = 32

[deposit]
terms = [
    { tooth = { strength = 0.2, scale = { px = 3.0 } } },
    { bristles = { count = 12, wander = 0.3 } },
]
levels = [{ threshold = 0.25, tone = 0.35 }, { threshold = 0.45, tone = 0.7 }]

[budget]
max_vertices_per_mu = 65536
max_cells = 262144
max_instances = 0
"#;

/// Knots along `path` (map units, at `t` from 0 to 1), `n` of them, with pressure `pressure(t)`
/// and a speed that rises where the knots are far apart.
fn knots(n: usize, path: impl Fn(f64) -> (f64, f64), pressure: impl Fn(f64) -> f64, origin: (f64, f64)) -> Vec<Knot> {
    let mut out: Vec<Knot> = Vec::with_capacity(n);
    let mut u = 0.0f64;
    let mut prev: Option<(f64, f64)> = None;
    for i in 0..n {
        let t = i as f64 / (n - 1) as f64;
        let (x, y) = path(t);
        let (x, y) = (x + origin.0, y + origin.1);
        let step = prev.map_or(0.0, |(px, py)| ((x - px).powi(2) + (y - py).powi(2)).sqrt());
        u += step;
        prev = Some((x, y));
        let speed = (step * 120.0 * Q) as u32;
        let knot = Knot {
            x: (x * Q).round() as i64,
            y: (y * Q).round() as i64,
            u: (u * Q).round() as i64,
            dt_ms: 8,
            pressure: (pressure(t).clamp(0.0, 1.0) * 65535.0) as u16,
            tilt_x: 0,
            tilt_y: 0,
            twist: 0,
            speed,
        };
        if out.last().is_none_or(|k| k.u < knot.u) {
            out.push(knot);
        }
    }
    out
}

fn turn(t: f64) -> (f64, f64) {
    canon_sin_cos(t.rem_euclid(1.0))
}

/// The four mark strokes, placed at `origin`.
fn mark_strokes(origin: (f64, f64)) -> Vec<Vec<Knot>> {
    vec![
        // A wave, pressing harder in the middle.
        knots(90, |t| (20.0 + 340.0 * t, 30.0 + 18.0 * turn(2.0 * t).0), |t| 0.3 + 0.7 * turn(t / 2.0).0, origin),
        // A loop.
        knots(
            80,
            |t| {
                let (s, c) = turn(1.15 * t);
                (90.0 + 45.0 * c * (1.0 - 0.3 * t), 110.0 + 45.0 * s * (1.0 - 0.3 * t))
            },
            |t| 0.8 - 0.4 * t,
            origin,
        ),
        // A quick, light zigzag.
        knots(
            40,
            |t| {
                (
                    170.0 + 170.0 * t,
                    90.0 + if (t * 12.0) as i64 % 2 == 0 { 0.0 } else { 26.0 }
                        + 26.0 * (t * 12.0).fract() * if (t * 12.0) as i64 % 2 == 0 { 1.0 } else { -1.0 },
                )
            },
            |_| 0.35,
            origin,
        ),
        // A slow line pressing harder along it.
        knots(120, |t| (30.0 + 320.0 * t, 175.0 + 6.0 * turn(t).0), |t| 0.1 + 0.9 * t, origin),
    ]
}

struct Painter<'a> {
    pack: &'a Pack,
    bk: Bookkeeping,
}

impl Painter<'_> {
    fn ribbon(&mut self, brush: &str, mode: Mode, knots: Vec<Knot>) -> Result<Ribbon, String> {
        let recipe = self.pack.brush(brush).ok_or(format!("the development pack has no brush {brush}"))?;
        Ok(Ribbon {
            id: self.bk.ids.allocate().map_err(|e| e.message().english())?,
            brush: BrushRef { id: BrushId::new(brush).map_err(|e| e.message().english())?, version: recipe.version },
            seed: Seed(self.bk.ids.allocate().map_err(|e| e.message().english())?.raw()),
            hand_version: 1,
            mode,
            draw_scale: 1.0,
            lattice_pitch: if recipe.lattice.is_some() { recipe.lattice_pitch(1.0).map_err(|e| e.message().english())? } else { 0 },
            device: Device::Pen,
            parts: vec![Part { knots }],
            overrides: Overrides::default(),
        })
    }

    fn marks(&mut self, brush: &str, origin: (f64, f64), erase: bool) -> Result<ObjectContent, String> {
        let mut entries = Vec::new();
        for k in mark_strokes(origin) {
            entries.push(Entry::ribbon(self.ribbon(brush, Mode::Add, k)?).unwrap());
        }
        if erase {
            let across = knots(30, |t| (250.0 + 40.0 * t, 10.0 + 190.0 * t), |_| 0.9, origin);
            entries.push(Entry::ribbon(self.ribbon(brush, Mode::Remove, across)?).unwrap());
        }
        Ok(ObjectContent::new("Marks", Payload::Painted { kind: PaintedKind::MarkGroup, painted: Painted { base: None, entries, outline: Outline::empty() } }))
    }

    fn land(&mut self, origin: (f64, f64)) -> Result<ObjectContent, String> {
        let recipe = self.pack.brush("land-rough").ok_or("the development pack has no land-rough brush")?.clone();
        let mut strokes: Vec<(Mode, Vec<Knot>)> = Vec::new();
        // The island: a spiral filling a disc, and a cape.
        strokes.push((
            Mode::Add,
            knots(
                160,
                |t| {
                    let (s, c) = turn(3.0 * t);
                    let r = 85.0 * (1.0 - 0.85 * t);
                    (170.0 + 1.3 * r * c, 105.0 + r * s)
                },
                |_| 0.9,
                origin,
            ),
        ));
        strokes.push((Mode::Add, knots(40, |t| (250.0 + 70.0 * t, 120.0 + 30.0 * turn(t / 2.0).0), |t| 1.0 - 0.6 * t, origin)));
        // A bay, cut by erasing.
        strokes.push((Mode::Remove, knots(30, |t| (60.0 + 50.0 * t, 40.0 + 45.0 * t), |t| 0.5 + 0.5 * t, origin)));
        // An islet a little off the cape (its line merges with the island's), and one farther off.
        strokes.push((Mode::Add, knots(12, |t| (338.0 + 12.0 * t, 165.0 + 8.0 * t), |_| 0.6, origin)));
        strokes.push((Mode::Add, knots(16, |t| (40.0 + 25.0 * t, 190.0 - 6.0 * t), |_| 0.7, origin)));
        let mut outline = Outline::empty();
        let mut entries = Vec::new();
        for (mode, k) in strokes {
            let ribbon = self.ribbon("land-rough", mode, k)?;
            outline = apply_ribbon(&outline, &ribbon, &recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget))
                .map_err(|e| e.message().english())?
                .outline;
            entries.push(Entry::ribbon(ribbon).map_err(|e| e.message().english())?);
        }
        Ok(ObjectContent::new("Island", Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries, outline } }))
    }
}

fn new_map(bk: &mut Bookkeeping, area: GridRect) -> Result<Map, String> {
    let meta = MapMeta {
        id: MapId::from_bytes([6; 16]),
        kind: MapKind::World,
        title: "Look check".into(),
        extent: area,
        seed: Seed(42),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, bk).map_err(|e| e.message().english())?;
    let sheet = PaperSheet {
        id: bk.ids.allocate().map_err(|e| e.message().english())?,
        preset: PackItemRef {
            pack: RefId::new("development").map_err(|e| e.message().english())?,
            id: RefId::new("plain").map_err(|e| e.message().english())?,
        },
        recipe_version: 1,
        params: PaperParams { folds: Folds { cols: 0, rows: 0 }, ..PaperParams::default() },
        seed: Seed(11),
        surface: None,
    };
    map.with_paper(Some(sheet)).map_err(|e| e.message().english())
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> GridRect {
    GridRect::new(GridPoint::new((x0 * Q) as i64, (y0 * Q) as i64), GridPoint::new((x1 * Q) as i64, (y1 * Q) as i64))
}

/// A sink that keeps what it is given.
struct Bytes(Vec<u8>);

impl Sink for Bytes {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

struct Out {
    dir: NativeDir,
    look: Look,
    written: Vec<String>,
}

impl Out {
    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        write_durable(&self.dir, &Name::new(name).map_err(|e| e.detail().to_owned())?, bytes).map_err(|e| format!("{name}: {}", e.detail()))?;
        self.written.push(name.to_owned());
        Ok(())
    }

    /// `map` drawn over `area` as `<name>.png` and `.svg`, and over `close` as `<name>-closeup.png`.
    fn scene(&mut self, pack: &Pack, map: &Map, name: &str, area: GridRect, close: GridRect) -> Result<(), String> {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let brushes = Brushes { packs: &[std::sync::Arc::new(pack.clone())], pinned: &[], edge_lod: EdgeLod::FULL, compose: BooleanBudget::default() };
        let built = build_painted_list(
            View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            &self.look,
            &brushes,
            Lod::FULL,
            area,
            &Partition::none(),
            &mut work,
        )
        .map_err(|e| e.message().english())?;
        for n in &built.notices {
            println!("{name}: notice: {}", n.message().english());
        }
        let side = |r: GridRect, scale: f64| {
            let w = ((r.max().x - r.min().x) as f64 / Q * scale).round() as u32;
            let h = ((r.max().y - r.min().y) as f64 / Q * scale).round() as u32;
            (w, h)
        };
        for (file, r, scale) in [(format!("{name}.png"), area, SCALE), (format!("{name}-closeup.png"), close, CLOSE)] {
            let (w, h) = side(r, scale);
            let target = Target::raster(r, w, h).map_err(|e| e.message().english())?;
            let mut png = Bytes(Vec::new());
            fantasymapcraft_render::write_png(&built.list, target, &mut png, &cancel, &NoProgress).map_err(|e| e.message().english())?;
            self.write(&file, &png.0)?;
        }
        let target = Target::vector(area, TargetKind::Svg).map_err(|e| e.message().english())?;
        let mut svg = Bytes(Vec::new());
        fantasymapcraft_render::write_svg(&built.list, target.area(), &mut svg, &cancel, &NoProgress).map_err(|e| e.message().english())?;
        self.write(&format!("{name}.svg"), &svg.0)
    }
}

fn run(folder: &str) -> Result<Vec<String>, String> {
    let pack = fantasymapcraft_engine::looks::development_pack().map_err(|e| e.message().english())?;
    let look = read_look(LOOK.as_bytes(), &PackLimits::default()).map_err(|e| e.message().english())?;
    let mut out = Out { dir: NativeDir::open(folder).map_err(|e| format!("{folder}: {}", e.detail()))?, look, written: Vec::new() };
    let mut painter = Painter { pack: &pack, bk: Bookkeeping::default() };
    let scene = rect(0.0, 0.0, 400.0, 220.0);

    let solo = |painter: &mut Painter<'_>, core: CoreKind, content: ObjectContent| -> Result<Map, String> {
        let map = new_map(&mut painter.bk, scene)?;
        Ok(map.with_new_object(core, None, content, &mut painter.bk).map_err(|e| e.message().english())?.0)
    };
    let content = painter.marks("solid-rough", (0.0, 0.0), false)?;
    let map = solo(&mut painter, CoreKind::WorldLand, content)?;
    out.scene(&pack, &map, "solid-rough", scene, rect(40.0, 70.0, 140.0, 145.0))?;
    let content = painter.marks("dry", (0.0, 0.0), true)?;
    let map = solo(&mut painter, CoreKind::WorldLand, content)?;
    out.scene(&pack, &map, "dry", scene, rect(40.0, 70.0, 140.0, 145.0))?;
    let variants = Pack::load(&[("pack.toml", VARIANT_MANIFEST.as_bytes()), ("brushes/dry-variant.toml", DRY_VARIANT.as_bytes())], &PackLimits::default())
        .map_err(|e| e.message().english())?;
    let mut varied = Painter { pack: &variants, bk: Bookkeeping::default() };
    let content = varied.marks("dry-variant", (0.0, 0.0), true)?;
    let map = solo(&mut varied, CoreKind::WorldLand, content)?;
    out.scene(&variants, &map, "dry-variant", scene, rect(40.0, 70.0, 140.0, 145.0))?;
    let content = painter.land((0.0, 0.0))?;
    let map = solo(&mut painter, CoreKind::WorldLand, content)?;
    out.scene(&pack, &map, "land-rough", scene, rect(290.0, 120.0, 390.0, 195.0))?;

    // The three together: the island, with Solid-rough marks over the sea and Dry ones over land.
    let all = rect(0.0, 0.0, 800.0, 460.0);
    let mut map = new_map(&mut painter.bk, all)?;
    let island = painter.land((200.0, 120.0))?;
    let solid = painter.marks("solid-rough", (400.0, 0.0), false)?;
    let dry = painter.marks("dry", (0.0, 240.0), false)?;
    for content in [island, solid, dry] {
        map = map.with_new_object(CoreKind::WorldLand, None, content, &mut painter.bk).map_err(|e| e.message().english())?.0;
    }
    out.scene(&pack, &map, "all", all, rect(340.0, 140.0, 440.0, 215.0))?;
    Ok(out.written)
}

fn main() -> ExitCode {
    let folder = std::env::args().nth(1).unwrap_or_else(|| "target/look-check".to_owned());
    match run(&folder) {
        Ok(written) => {
            for f in written {
                println!("{folder}/{f}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("look check: {e}");
            ExitCode::FAILURE
        }
    }
}
