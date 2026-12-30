//! The world generator's review sheet (R5 WG1): eight generated worlds at different land shares,
//! roughness, landmass counts and seeds, then six sketched outlines, each beside the land the coast
//! synthesiser makes from it (sketch in red over the land), then one sketch with the same settings
//! and a river mouth (a red dot) at four seeds. Written as
//! `target/pipeline/worldgen/sheet.png`, drawn by `render` from a `derive` display list as the
//! pack sheets are.
//!
//! ```sh
//! cargo run -p fantasymapcraft-packtool --example worldgen-sheet
//! ```

use std::path::Path;
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Limits, Parallel, Quanta};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint, PathStyle, Target, ViewId};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_worldgen::{LandParams, OutlineParams, generate_land, outline_to_land};
use packtool::out::{Out, pipeline_folder};

const Q: i64 = 1024;
/// A cell, in map units, and the gap around its drawing.
const CELL: (i64, i64) = (640, 440);
const GAP: i64 = 20;
const PAPER: Colour = Colour([0xef, 0xe3, 0xc6, 255]);
const SEA: Colour = Colour([0x9e, 0xc2, 0xcf, 255]);
const LAND: Colour = Colour([0xe2, 0xd0, 0xa0, 255]);
const INK: Colour = Colour([0x3b, 0x2f, 0x22, 255]);
const SKETCH: Colour = Colour([0xc0, 0x39, 0x2b, 255]);

struct InOrder;

impl Parallel for InOrder {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(job);
    }
}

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

type Res<T> = std::result::Result<T, String>;

fn shifted(region: &MultiPolygon, dx: i64, dy: i64) -> Res<MultiPolygon> {
    let loops: Vec<Vec<GridPoint>> = region.rings().map(|r| r.points().iter().map(|p| GridPoint::new(p.x + dx, p.y + dy)).collect()).collect();
    MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).map_err(|e| e.to_string())
}

fn rect(x: i64, y: i64, w: i64, h: i64) -> Res<MultiPolygon> {
    let r = [GridPoint::new(x, y), GridPoint::new(x, y + h), GridPoint::new(x + w, y + h), GridPoint::new(x + w, y)];
    MultiPolygon::from_loops(&[r], &Limits::default(), &BooleanBudget::default()).map_err(|e| e.to_string())
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

fn stroke(region: MultiPolygon, width: i64, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Stroke { width: Quanta(width) }, paint: Paint::Solid(colour) }
}

/// The cell at column `c`, row `r`: its top left, in quanta.
fn cell(c: i64, r: i64) -> (i64, i64) {
    (c * CELL.0 * Q, r * CELL.1 * Q)
}

/// Sketched outlines, in map units, as a person might click them.
const SKETCHES: [&[(i64, i64)]; 6] = [
    &[(100, 40), (260, 60), (330, 150), (300, 260), (200, 300), (90, 270), (40, 160)],
    &[(20, 20), (140, 20), (140, 200), (340, 200), (340, 330), (20, 330)],
    &[(0, 100), (120, 0), (300, 20), (360, 150), (280, 120), (180, 110), (120, 170), (180, 260), (300, 240), (220, 330), (60, 300)],
    &[(20, 160), (90, 60), (200, 30), (330, 50), (380, 140), (340, 250), (230, 300), (110, 290)],
    &[(30, 60), (380, 40), (390, 120), (240, 140), (230, 330), (150, 330), (140, 150), (20, 140)],
    &[(190, 10), (230, 120), (360, 120), (260, 190), (300, 320), (190, 240), (80, 320), (120, 190), (20, 120), (150, 120)],
];

fn main() -> std::result::Result<(), String> {
    let limits = Limits::default();
    let mut items = Vec::new();
    let (cols, rows) = (4i64, 6i64);
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(cols * CELL.0 * Q, rows * CELL.1 * Q));
    items.push(fill(rect(0, 0, cols * CELL.0 * Q, rows * CELL.1 * Q)?, PAPER));

    // Eight worlds: (share, roughness, landmasses, size spread, seed).
    let worlds = [
        (0.30, 0.2, 1, 0.0, 11),
        (0.40, 0.5, 3, 0.5, 12),
        (0.50, 0.8, 4, 0.8, 13),
        (0.25, 1.0, 8, 0.6, 14),
        (0.60, 0.4, 2, 0.2, 15),
        (0.35, 0.6, 5, 1.0, 16),
        (0.45, 0.3, 3, 0.0, 17),
        (0.20, 0.9, 12, 0.5, 18),
    ];
    for (k, &(land_share, roughness, landmasses, size_spread, seed)) in worlds.iter().enumerate() {
        let k = k as i64;
        let (x, y) = cell(k % cols, k / cols);
        let (x, y) = (x + GAP * Q, y + GAP * Q);
        let p = LandParams { width: Mu(600.0), height: Mu(400.0), land_share, roughness, landmasses, size_spread, detail: 6 };
        let made = generate_land(&p, Seed(seed), &limits, &InOrder).map_err(|e| e.to_string())?;
        println!(
            "world {}: share {:.3} (asked {land_share}), landmasses {} of {}, islets {}, {} points",
            k + 1,
            made.report.land_share,
            made.report.landmasses,
            made.report.asked,
            made.report.islets,
            made.report.vertices
        );
        items.push(fill(rect(x, y, 600 * Q, 400 * Q)?, SEA));
        let land = shifted(&made.land, x, y)?;
        items.push(fill(land.clone(), LAND));
        items.push(stroke(land, Q * 3 / 2, INK));
    }

    // Six sketches, each beside its land: (rockiness, band, inlets, seed).
    let styles = [(0.0, 30.0, 1, 1), (1.0, 30.0, 0, 2), (0.5, 24.0, 2, 3), (0.3, 30.0, 3, 4), (0.7, 20.0, 1, 5), (0.5, 26.0, 0, 6)];
    for (k, (sketch, &(rockiness, band, inlets, seed))) in SKETCHES.iter().zip(styles.iter()).enumerate() {
        let k = k as i64;
        let row = 2 + k / 2;
        let col = (k % 2) * 2;
        let points: Vec<GridPoint> = sketch.iter().map(|&(x, y)| GridPoint::new((x + 120) * Q, (y + 40) * Q)).collect();
        let params = OutlineParams { band: Mu(band), rockiness, inlets, ..OutlineParams::default() };
        let coast = outline_to_land(&points, &params, Seed(seed), &limits).map_err(|e| e.to_string())?;
        let outline = MultiPolygon::from_loops(&[&points[..]], &limits, &BooleanBudget::default()).map_err(|e| e.to_string())?;
        let (sx, sy) = cell(col, row);
        let (lx, ly) = cell(col + 1, row);
        items.push(fill(rect(sx + GAP * Q, sy + GAP * Q, 600 * Q, 400 * Q)?, PAPER));
        items.push(stroke(shifted(&outline, sx, sy)?, 2 * Q, SKETCH));
        items.push(fill(rect(lx + GAP * Q, ly + GAP * Q, 600 * Q, 400 * Q)?, SEA));
        let land = shifted(&coast.land, lx, ly)?;
        items.push(fill(land.clone(), LAND));
        items.push(stroke(land, Q * 3 / 2, INK));
        items.push(stroke(shifted(&outline, lx, ly)?, Q / 2, SKETCH));
        println!("sketch {}: rockiness {rockiness}, band {band}, {} runs, {} inlets", k + 1, coast.runs.len(), coast.inlets.len());
    }

    // One sketch, the same settings and a river mouth, four seeds.
    let sketch: Vec<GridPoint> = SKETCHES[3].iter().map(|&(x, y)| GridPoint::new((x + 120) * Q, (y + 40) * Q)).collect();
    let mouth = GridPoint::new((sketch[0].x + sketch[1].x) / 2, (sketch[0].y + sketch[1].y) / 2);
    let params = OutlineParams { band: Mu(24.0), rockiness: 0.5, inlets: 2, mouths: vec![mouth], ..OutlineParams::default() };
    let outline = MultiPolygon::from_loops(&[&sketch[..]], &limits, &BooleanBudget::default()).map_err(|e| e.to_string())?;
    for (k, seed) in [21u64, 22, 23, 24].into_iter().enumerate() {
        let coast = outline_to_land(&sketch, &params, Seed(seed), &limits).map_err(|e| e.to_string())?;
        let (x, y) = cell(k as i64, 5);
        items.push(fill(rect(x + GAP * Q, y + GAP * Q, 600 * Q, 400 * Q)?, SEA));
        let land = shifted(&coast.land, x, y)?;
        items.push(fill(land.clone(), LAND));
        items.push(stroke(land, Q * 3 / 2, INK));
        items.push(stroke(shifted(&outline, x, y)?, Q / 2, SKETCH));
        items.push(fill(rect(x + mouth.x - 4 * Q, y + mouth.y - 4 * Q, 8 * Q, 8 * Q)?, SKETCH));
        println!("seed {seed}: {} runs, {} inlets, lost mouths {:?}", coast.runs.len(), coast.inlets.len(), coast.lost_mouths);
    }

    let list = DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL).map_err(|e| e.to_string())?;
    let target = Target::raster(area, (cols * CELL.0) as u32, (rows * CELL.1) as u32).map_err(|e| e.to_string())?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&list, target, &mut png, &CancelToken::new(), &NoProgress).map_err(|e| e.to_string())?;
    let out = Out::new(&pipeline_folder(), None).map_err(|e| e.to_string())?;
    let dir = out.dir(&out.path().join("worldgen")).map_err(|e| e.to_string())?;
    let path = out.file(&dir.join("sheet.png")).map_err(|e| e.to_string())?;
    std::fs::write(&path, &png.0).map_err(|e| format!("{}: {e}", Path::new(&path).display()))?;
    println!("wrote {}", path.display());
    Ok(())
}
