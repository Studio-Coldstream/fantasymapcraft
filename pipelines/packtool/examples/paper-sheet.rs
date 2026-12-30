//! The weathered paper's preset sheet (R5 PA1): eight papers from fresh to old and from smooth to
//! ragged edges, each on a 1000 × 700 map-unit page over a dark table with a soft shadow; below
//! them, the top left corner of four of them at four times the size. Written as
//! `target/pipeline/paper/sheet.png`, drawn by `render` from a `derive` display list as the pack
//! sheets are. The edge, the wear, the age tint, (recipe 2, D239) the stains and (recipe 3) the foxing and
//! (recipe 4) the burnt edge and its char and (recipe 5) the folds and (recipe 6) the grain and (recipe 7) the mottle are drawn, the grain's tiles as patterns and the marks over
//! the sheet, clipped to it.
//!
//! ```sh
//! cargo run -p fantasymapcraft-packtool --example paper-sheet --release
//! ```

use std::path::Path;
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, ObjectId, Parallel, Seed};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Opacity, Paint, PathStyle, Pattern, Target, ViewId};
use fantasymapcraft_doc::{CoreKind, PackItemRef, PaperParams, PaperSheet, RefId};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_paper::sheet;
use packtool::out::{Out, pipeline_folder};

const Q: i64 = 1024;
/// A cell and the page in it, in map units.
const CELL: (i64, i64) = (1100, 800);
const PAGE: (i64, i64) = (1000, 700);
/// Pixels per map unit.
const SCALE: f64 = 0.6;
const ZOOM: i64 = 4;
const TABLE: Colour = Colour([0x2b, 0x26, 0x21, 255]);
const SHADOW: Colour = Colour([0x08, 0x06, 0x04, 255]);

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

fn group(items: Vec<Item>, opacity: f64, clip: Option<fantasymapcraft_derive::ClipRef>) -> Res<Item> {
    let opacity = Opacity::new(opacity).map_err(|e| e.to_string())?;
    Ok(Item::Group { layer: CoreKind::WorldPaper, object: None, consequence: false, opacity, clip, items })
}

fn paper(params: PaperParams, seed: u64) -> Res<PaperSheet> {
    let id = |s: &str| RefId::new(s).map_err(|e| e.to_string());
    Ok(PaperSheet {
        id: ObjectId::from_raw(1).ok_or("object id")?,
        preset: PackItemRef { pack: id("sheet")?, id: id("preset")? },
        recipe_version: fantasymapcraft_paper::RECIPE.version,
        params,
        seed: Seed(seed),
        surface: None,
    })
}

/// The sheet of `p` on a page of `w` × `h` map units at (`x`, `y`) quanta, with its shadow.
fn drawn(p: &PaperSheet, defs: &mut Defs, x: i64, y: i64, w: i64, h: i64) -> Res<(Vec<Item>, String)> {
    let page = GridRect::new(GridPoint::new(x, y), GridPoint::new(x + w * Q, y + h * Q));
    let s = sheet(p, page, &Limits::default(), &InOrder).map_err(|e| e.to_string())?;
    let shadow_offset = (w.min(h) * Q) / 160;
    let shadow = group(vec![fill(shifted(&s.outline, shadow_offset / 2, shadow_offset)?, SHADOW)], 0.55, None)?;
    let vertices: usize = s.outline.rings().map(|r| r.points().len()).sum();
    let not_drawn: Vec<&str> = s.not_drawn.iter().map(|n| n.param()).collect();
    let note = format!(
        "drawn: jaggedness {:.2}, wear {:.2}, tint {:.2}; colour #{:02x}{:02x}{:02x}; {vertices} points; not drawn yet: {not_drawn:?}",
        s.drawn.jaggedness, s.drawn.wear, s.drawn.tint, s.colour.0[0], s.colour.0[1], s.colour.0[2]
    );
    let stains = s.marks.len();
    let clip = defs.add_clip(Arc::new(s.outline.clone())).map_err(|e| e.to_string())?;
    // The grain's tiles as patterns over the sheet, beneath the marks, as `derive` draws them.
    let mut items = Vec::new();
    for tile in &s.grain {
        let marks = tile.marks.iter().map(|m| (Arc::new(m.region.clone()), m.colour)).collect();
        let pattern = Pattern::new(GridPoint::new(tile.side, tile.side), None, marks).map_err(|e| e.to_string())?;
        let r = defs.add_pattern(Arc::new(pattern)).map_err(|e| e.to_string())?;
        items.push(Item::Path { geom: Arc::new(s.outline.clone()), style: PathStyle::Fill, paint: Paint::Pattern(r) });
    }
    items.extend(s.marks.into_iter().map(|m| fill(m.region, m.colour)));
    let marks = group(items, 1.0, Some(clip))?;
    Ok((vec![shadow, fill(s.outline, s.colour), marks], format!("{note}; {stains} marks")))
}

fn main() -> Res<()> {
    // (name, age, edge jaggedness, edge wear, tint, stains, foxing, burn, folds, seed): fresh to old, smooth to
    // ragged.
    let presets = [
        ("fresh, clean cut", 0.0, 0.0, 0.0, 0.05, 0.0, 0.0, 0.0, (0, 0), 1),
        ("fresh, soft edge", 0.05, 0.25, 0.05, 0.1, 0.0, 0.0, 0.0, (0, 0), 2),
        ("new, deckle edge", 0.1, 0.85, 0.05, 0.15, 0.0, 0.0, 0.0, (0, 0), 3),
        ("handled", 0.3, 0.3, 0.35, 0.2, 0.0, 0.2, 0.0, (1, 0), 4),
        ("well-travelled", 0.5, 0.4, 0.45, 0.3, 0.55, 0.35, 0.0, (1, 1), 5),
        ("worn smooth", 0.55, 0.1, 0.9, 0.35, 0.0, 0.5, 0.0, (2, 1), 6),
        ("old and ragged", 0.8, 0.7, 0.6, 0.5, 0.8, 0.7, 0.35, (3, 2), 7),
        ("ancient", 1.0, 1.0, 1.0, 0.8, 1.0, 1.0, 0.7, (1, 1), 8),
    ];
    let (cols, rows) = (4i64, 3i64);
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(cols * CELL.0 * Q, rows * CELL.1 * Q));
    let mut items = vec![fill(rect(0, 0, cols * CELL.0 * Q, rows * CELL.1 * Q)?, TABLE)];
    let mut defs = Defs::default();
    let pad = ((CELL.0 - PAGE.0) / 2 * Q, (CELL.1 - PAGE.1) / 2 * Q);
    let mut sheets = Vec::new();
    for (k, &(name, age, edge_jaggedness, edge_wear, tint, stains, foxing, burn, (fold_cols, fold_rows), seed)) in presets.iter().enumerate() {
        let k = k as i64;
        let p = paper(
            PaperParams {
                age,
                edge_jaggedness,
                edge_wear,
                tint,
                stains,
                foxing,
                burn,
                folds: fantasymapcraft_doc::Folds { cols: fold_cols, rows: fold_rows },
                // The spike's grain by age; none on the fresh sheet.
                grain: if age == 0.0 { 0.0 } else { 0.35 + 0.45 * age },
            },
            seed,
        )?;
        let (x, y) = ((k % cols) * CELL.0 * Q + pad.0, (k / cols) * CELL.1 * Q + pad.1);
        let (drawn_items, note) = drawn(&p, &mut defs, x, y, PAGE.0, PAGE.1)?;
        items.extend(drawn_items);
        println!("{}. {name} (age {age}, edge jaggedness {edge_jaggedness}, edge wear {edge_wear}, tint {tint}): {note}", k + 1);
        sheets.push(p);
    }
    // The top left corner of four of them at four times the size, each clipped to its cell.
    for (col, &k) in [0usize, 3, 6, 7].iter().enumerate() {
        let col = col as i64;
        let (cx, cy) = (col * CELL.0 * Q, 2 * CELL.1 * Q);
        let clip = defs.add_clip(Arc::new(rect(cx + Q * 10, cy + Q * 10, (CELL.0 - 20) * Q, (CELL.1 - 20) * Q)?)).map_err(|e| e.to_string())?;
        let p = sheets.get(k).ok_or("preset")?;
        let (drawn_items, _) = drawn(p, &mut defs, cx + pad.0, cy + pad.1, PAGE.0 * ZOOM, PAGE.1 * ZOOM)?;
        items.push(group(drawn_items, 1.0, Some(clip))?);
        println!("zoom {}: preset {} at {ZOOM}x, its top left corner", col + 1, k + 1);
    }

    let list = DisplayList::new(items, defs, ViewId(0), Lod::FULL).map_err(|e| e.to_string())?;
    let (px_w, px_h) = ((cols * CELL.0) as f64 * SCALE, (rows * CELL.1) as f64 * SCALE);
    let target = Target::raster(area, px_w as u32, px_h as u32).map_err(|e| e.to_string())?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&list, target, &mut png, &CancelToken::new(), &NoProgress).map_err(|e| e.to_string())?;
    let out = Out::new(&pipeline_folder(), None).map_err(|e| e.to_string())?;
    let dir = out.dir(&out.path().join("paper")).map_err(|e| e.to_string())?;
    let path = out.file(&dir.join("sheet.png")).map_err(|e| e.to_string())?;
    std::fs::write(&path, &png.0).map_err(|e| format!("{}: {e}", Path::new(&path).display()))?;
    println!("wrote {}", path.display());
    Ok(())
}
