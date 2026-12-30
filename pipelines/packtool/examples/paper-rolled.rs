//! The rolled sheet's look (D239 RP2b): one aged sheet with a few shapes of ink on it, drawn flat by
//! `render`, then rolled at its edges by `paper::roll` and drawn by `render::rolled` with the flat
//! picture as its texture, over a dark table: rolled top and bottom, rolled at the left with flared
//! ends, and loose. Written as `target/pipeline/paper/rolled.png`. The rolls' shadows on the sheet
//! and the table and the occlusion inside them are drawn (RP2c); the cut edge's rim is not.
//!
//! ```sh
//! cargo run -p fantasymapcraft-packtool --example paper-rolled --release
//! ```

use std::path::Path;
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, ObjectId, Parallel, Seed};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Opacity, Paint, PathStyle, Pattern, Pixels, Target, ViewId};
use fantasymapcraft_doc::{CoreKind, PackItemRef, PaperParams, PaperSheet, RefId, RollEdges, RollSurface};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_paper::{roll, sheet};
use fantasymapcraft_render::Raster;
use fantasymapcraft_render::rolled::{Picture, Rolled, Surface, Zone, draw, projected_bounds};
use packtool::out::{Out, pipeline_folder};

const Q: i64 = 1024;
const PAGE: (i64, i64) = (1000, 700);
/// Pixels of the flat picture across the page, and of each rolled view.
const FLAT_W: u32 = 2000;
const VIEW_W: u32 = 1100;
const TABLE: [u8; 3] = [0x2b, 0x26, 0x21];
const INK: Colour = Colour([0x4a, 0x3a, 0x2a, 230]);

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

fn region(loops: &[Vec<GridPoint>]) -> Res<MultiPolygon> {
    MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default()).map_err(|e| e.to_string())
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

/// A rough island of `r` map units about (`cx`, `cy`), its radius wobbling with `k`.
fn island(cx: f64, cy: f64, r: f64, k: f64) -> Vec<GridPoint> {
    (0..96)
        .map(|i| {
            let t = i as f64 / 96.0 * std::f64::consts::TAU;
            let rr = r * (1.0 + 0.18 * (3.0 * t + k).sin() + 0.09 * (7.0 * t + 2.0 * k).sin());
            GridPoint::new(((cx + rr * t.cos()) * Q as f64) as i64, ((cy + rr * t.sin()) * Q as f64) as i64)
        })
        .collect()
}

/// A line of `w` map units through the points, as a thin rectangle per step.
fn line(points: &[(f64, f64)], w: f64) -> Vec<Vec<GridPoint>> {
    points
        .windows(2)
        .map(|p| {
            let ((x0, y0), (x1, y1)) = (p[0], p[1]);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let len = (dx * dx + dy * dy).sqrt();
            let (nx, ny) = (-dy / len * w / 2.0, dx / len * w / 2.0);
            [(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)]
                .iter()
                .map(|&(x, y)| GridPoint::new((x * Q as f64) as i64, (y * Q as f64) as i64))
                .collect()
        })
        .collect()
}

fn main() -> Res<()> {
    let id = |s: &str| RefId::new(s).map_err(|e| e.to_string());
    let paper = PaperSheet {
        id: ObjectId::from_raw(1).ok_or("object id")?,
        preset: PackItemRef { pack: id("sheet")?, id: id("preset")? },
        recipe_version: fantasymapcraft_paper::RECIPE.version,
        params: PaperParams {
            age: 0.5,
            edge_jaggedness: 0.4,
            edge_wear: 0.45,
            tint: 0.3,
            stains: 0.5,
            foxing: 0.35,
            folds: fantasymapcraft_doc::Folds { cols: 1, rows: 1 },
            grain: 0.55,
            ..PaperParams::default()
        },
        seed: Seed(5),
        surface: None,
    };
    let page = GridRect::new(GridPoint::new(0, 0), GridPoint::new(PAGE.0 * Q, PAGE.1 * Q));
    let s = sheet(&paper, page, &Limits::default(), &InOrder).map_err(|e| e.to_string())?;
    let back = [s.colour.0[0], s.colour.0[1], s.colour.0[2]];

    // The flat picture: the sheet, its grain and marks, and some ink, clipped to it.
    let mut defs = Defs::default();
    let clip = defs.add_clip(Arc::new(s.outline.clone())).map_err(|e| e.to_string())?;
    let mut over = Vec::new();
    for tile in &s.grain {
        let marks = tile.marks.iter().map(|m| (Arc::new(m.region.clone()), m.colour)).collect();
        let pattern = Pattern::new(GridPoint::new(tile.side, tile.side), None, marks).map_err(|e| e.to_string())?;
        let r = defs.add_pattern(Arc::new(pattern)).map_err(|e| e.to_string())?;
        over.push(Item::Path { geom: Arc::new(s.outline.clone()), style: PathStyle::Fill, paint: Paint::Pattern(r) });
    }
    over.extend(s.marks.iter().map(|m| fill(m.region.clone(), m.colour)));
    over.push(fill(region(&[island(330.0, 330.0, 170.0, 0.4), island(720.0, 260.0, 110.0, 1.9), island(690.0, 520.0, 80.0, 3.1)])?, INK));
    over.push(fill(region(&line(&[(60.0, 60.0), (940.0, 60.0), (940.0, 640.0), (60.0, 640.0), (60.0, 60.0)], 4.0))?, INK));
    over.push(fill(region(&line(&[(200.0, 600.0), (420.0, 520.0), (600.0, 600.0), (820.0, 420.0)], 3.0))?, INK));
    let opacity = Opacity::new(1.0).map_err(|e| e.to_string())?;
    let items = vec![
        fill(s.outline.clone(), s.colour),
        Item::Group { layer: CoreKind::WorldPaper, object: None, consequence: false, opacity, clip: Some(clip), items: over },
    ];
    let list = DisplayList::new(items, defs, ViewId(0), Lod::FULL).map_err(|e| e.to_string())?;
    let flat_h = (FLAT_W as i64 * PAGE.1 / PAGE.0) as u32;
    let target = Target::raster(page, FLAT_W, flat_h).map_err(|e| e.to_string())?;
    let raster = Raster::prepare(&list, target, &CancelToken::new(), &NoProgress).map_err(|e| e.to_string())?;
    // Band by band, stacked.
    let mut rgba = Vec::with_capacity(FLAT_W as usize * flat_h as usize * 4);
    for i in 0..raster.bands() {
        rgba.extend(raster.draw_band(i, &CancelToken::new(), &NoProgress).map_err(|e| e.to_string())?.into_rgba());
    }
    let flat = Pixels::new(FLAT_W, flat_h, rgba).map_err(|e| e.to_string())?;

    // Three rolls, side by side.
    let base = RollSurface {
        turns: 1.0,
        looseness: 0.3,
        taper: 0.0,
        skew: 0.3,
        waviness: 0.3,
        edges: RollEdges { top: true, bottom: true, left: false, right: false },
        corner_curl: 0.0,
        end_flare: [0.0, 0.0],
        seed: Seed(5),
        whole_map: false,
    };
    let looks = [
        ("rolled top and bottom", base.clone()),
        (
            "rolled at the left, its ends flared",
            RollSurface { turns: 1.4, edges: RollEdges { top: false, bottom: false, left: true, right: false }, end_flare: [0.7, 0.5], ..base.clone() },
        ),
        (
            "loose, rolled at the top",
            RollSurface { turns: 0.7, looseness: 1.0, taper: 0.5, edges: RollEdges { top: true, bottom: false, left: false, right: false }, ..base },
        ),
    ];
    let mut views = Vec::new();
    for (name, surface) in looks {
        let made = roll::rolls(&surface, 0.5, page, None, &s.outline, &InOrder);
        let step = (PAGE.1 * Q) as f64 / 300.0;
        let mesh = roll::mesh(&made, &s.outline, step, &InOrder).ok_or("no mesh")?;
        let surface = Surface { positions: &mesh.positions, flat: &mesh.flat, normals: &mesh.normals, triangles: &mesh.triangles, rim: &mesh.rim };
        let zones: Vec<Zone> = made.iter().map(|r| Zone { origin: r.origin, outward: r.outward }).collect();
        let [x0, y0, x1, y1] = projected_bounds(&surface).ok_or("no faces")?;
        // A margin of a twentieth of the page about the drawn sheet, the page's own shape.
        let m = (PAGE.0 * Q) as f64 / 20.0;
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let half_w = ((x1 - x0) / 2.0 + m).max(((y1 - y0) / 2.0 + m) * PAGE.0 as f64 / PAGE.1 as f64);
        let half_h = half_w * PAGE.1 as f64 / PAGE.0 as f64;
        let window = GridRect::new(GridPoint::new((cx - half_w) as i64, (cy - half_h) as i64), GridPoint::new((cx + half_w) as i64, (cy + half_h) as i64));
        let view_h = (VIEW_W as i64 * PAGE.1 / PAGE.0) as u32;
        let px = draw(
            Rolled { surface: &surface, zones: &zones, back, flat: None },
            &Picture { pixels: &flat, area: page },
            window,
            VIEW_W,
            view_h,
            &CancelToken::new(),
        )
        .map_err(|e| e.to_string())?;
        println!("{name}: {} rolls, {} vertices, {} triangles", made.len(), mesh.positions.len(), mesh.triangles.len());
        views.push(px);
    }

    // Side by side over the table (premultiplied over opaque).
    let view_h = views.first().map_or(1, Pixels::height) as usize;
    let (w, h) = (VIEW_W as usize * views.len(), view_h);
    let mut out = vec![0u8; w * h * 4];
    for (k, v) in views.iter().enumerate() {
        for y in 0..h {
            for x in 0..VIEW_W as usize {
                let src = &v.rgba()[(y * VIEW_W as usize + x) * 4..][..4];
                let dst = &mut out[(y * w + k * VIEW_W as usize + x) * 4..][..4];
                let a = u32::from(src[3]);
                for c in 0..3 {
                    dst[c] = (u32::from(src[c]) + u32::from(TABLE[c]) * (255 - a) / 255).min(255) as u8;
                }
                dst[3] = 255;
            }
        }
    }
    let sheet = Pixels::new(w as u32, h as u32, out).map_err(|e| e.to_string())?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_pixels_png(sheet, &mut png).map_err(|e| e.to_string())?;
    let out = Out::new(&pipeline_folder(), None).map_err(|e| e.to_string())?;
    let dir = out.dir(&out.path().join("paper")).map_err(|e| e.to_string())?;
    let path = out.file(&dir.join("rolled.png")).map_err(|e| e.to_string())?;
    std::fs::write(&path, &png.0).map_err(|e| format!("{}: {e}", Path::new(&path).display()))?;
    println!("wrote {}", path.display());
    Ok(())
}
