//! The review sheet of `fantasymapcraft-scatter` (R5 SC1), drawn by `render` the way the app
//! draws: eight panels of placed symbols as dots, a colour per mix item, each dot as large as the
//! symbol's footprint at its scale.
//!
//! Row one: the same area at density 0.3 and at 1; a mix weighted 1 : 3 : 9; full edge falloff.
//! Row two: a hole kept clear (an exclusion); a spray along a curve, kept on land; an area before
//! and after an edit (one vertex pulled out, one pushed in), the instances re-deriving keeps in
//! green and the new or changed ones in orange, those removed as small grey dots.
//!
//! `cargo run --release -p fantasymapcraft-packtool --example scatter_sheet -- <out.png>`; with
//! `--timing` it prints how long fills of a few densities take instead.

use std::sync::Arc;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, Mu, Parallel, QUANTA_PER_MU, Quanta, Seed};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint, PathStyle, Target, ViewId};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{FillArea, MixItem, PlacementOverrides, RefId, SymbolChoice};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, disc};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_scatter::{Existing, Mask, Placed, RECIPE_VERSION, ScatterBudget, Spray, fill, rederive, spray};

const CELL: i64 = 200;
const PX_PER_MU: i64 = 4;
const FOOTPRINT: f64 = 2.4;

const PAPER: Colour = Colour([0xf4, 0xec, 0xd8, 255]);
const LAND: Colour = Colour([0xe9, 0xdc, 0xb5, 255]);
const SEA: Colour = Colour([0x9c, 0xc3, 0xd5, 255]);
const INK: Colour = Colour([0x3b, 0x2f, 0x22, 255]);
const GUIDE: Colour = Colour([0xc0, 0x39, 0x2b, 255]);
const MIX: [Colour; 3] = [Colour([0x2e, 0x6b, 0x3a, 255]), Colour([0x7a, 0x4e, 0x2a, 255]), Colour([0x3f, 0x5f, 0x9a, 255])];
const KEPT: Colour = Colour([0x2e, 0x7d, 0x32, 255]);
const NEW: Colour = Colour([0xef, 0x8a, 0x17, 255]);
const GONE: Colour = Colour([0x9e, 0x9e, 0x9e, 255]);

type Error = Box<dyn std::error::Error>;

struct Threads(usize);

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let workers = self.0.max(1);
        std::thread::scope(|s| {
            for w in 0..workers {
                s.spawn(move || {
                    let mut i = w;
                    while i < n {
                        job(i);
                        i += workers;
                    }
                });
            }
        });
    }
}

fn q(mu: f64) -> i64 {
    (mu * QUANTA_PER_MU as f64) as i64
}

fn pt(o: GridPoint, x: f64, y: f64) -> GridPoint {
    GridPoint::new(o.x + q(x), o.y + q(y))
}

fn region(points: Vec<GridPoint>) -> Result<MultiPolygon, Error> {
    Ok(MultiPolygon::from_loops(&[points], &Limits::default(), &BooleanBudget::default())?)
}

/// A blob of `n` vertices round (`cx`, `cy`) in the panel at `o`, radius `r` wobbled by `wobble`.
fn blob(o: GridPoint, cx: f64, cy: f64, r: f64, wobble: &[f64]) -> Result<MultiPolygon, Error> {
    let n = wobble.len();
    region(
        (0..n)
            .map(|i| {
                let (sin, cos) = canon_sin_cos(i as f64 / n as f64);
                let rr = r * (1.0 + wobble[i]);
                pt(o, cx + rr * cos, cy + rr * sin)
            })
            .collect(),
    )
}

fn wobble(n: usize, seed: u64) -> Vec<f64> {
    (0..n).map(|i| ((i as u64 * 2_654_435_761 + seed * 97) % 1000) as f64 / 1000.0 * 0.35).collect()
}

fn mix(n: usize, weights: &[u32]) -> Result<Vec<MixItem>, Error> {
    (0..n)
        .map(|i| {
            Ok(MixItem {
                symbol: SymbolChoice::Slot { slot: RefId::new(format!("terrain.{i}"))?, variant_seed: Seed(i as u64) },
                weight: weights[i],
                style: Default::default(),
            })
        })
        .collect()
}

fn area(shape: MultiPolygon, density: f64, seed: u64) -> Result<FillArea, Error> {
    Ok(FillArea {
        shape,
        mix: mix(2, &[1, 1])?,
        spacing_mu: 7.0,
        density,
        size: [SCALE_ONE * 6 / 10, SCALE_ONE],
        rotation: [0, u16::MAX],
        flip: true,
        edge_falloff: 0.0,
        keep_on_land: false,
        seed: Seed(seed),
        recipe_version: RECIPE_VERSION,
        sources: Vec::new(),
        adapts: false,
        hidden: false,
        roads: None,
        water: None,
        bank_mu: None,
        off_places: false,
        settled: None,
    })
}

fn fill_item(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

fn ink(region: MultiPolygon, width_mu: f64, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Stroke { width: Quanta(q(width_mu).max(1)) }, paint: Paint::Solid(colour) }
}

fn dot(at: GridPoint, r_mu: f64) -> Result<MultiPolygon, Error> {
    Ok(MultiPolygon::new([Polygon::new(disc(at, Mu(r_mu), Mu(0.04), 64, &Limits::default())?, [])]))
}

fn dots(placed: &[Placed], colour: impl Fn(&Placed) -> Colour, items: &mut Vec<Item>) -> Result<(), Error> {
    for p in placed {
        let r = FOOTPRINT * f64::from(p.xform.scale) / f64::from(SCALE_ONE);
        let d = dot(p.xform.point(), r)?;
        items.push(fill_item(d.clone(), colour(p)));
        items.push(ink(d, 0.25, INK));
    }
    Ok(())
}

fn rect(a: GridPoint, b: GridPoint) -> Result<MultiPolygon, Error> {
    region(vec![a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)])
}

fn panel(i: i64) -> GridPoint {
    GridPoint::new(q(((i % 4) * CELL) as f64), q(((i / 4) * CELL) as f64))
}

fn build() -> Result<(DisplayList, GridRect), Error> {
    let (limits, budget, threads) = (Limits::default(), ScatterBudget::default(), Threads(4));
    let fp2 = [Mu(FOOTPRINT), Mu(FOOTPRINT)];
    let area_rect = GridRect::new(GridPoint::new(0, 0), GridPoint::new(q((4 * CELL) as f64), q((2 * CELL) as f64)));
    let mut items = vec![fill_item(rect(area_rect.min(), area_rect.max())?, PAPER)];
    let frame = |o: GridPoint, items: &mut Vec<Item>| -> Result<(), Error> {
        items.push(ink(rect(pt(o, 1.0, 1.0), pt(o, CELL as f64 - 1.0, CELL as f64 - 1.0))?, 0.5, INK));
        Ok(())
    };
    let by_mix = |p: &Placed| MIX[p.mix % 3];

    // 1, 2: two densities.
    for (i, density) in [(0, 0.3), (1, 1.0)] {
        let o = panel(i);
        let shape = blob(o, 100.0, 100.0, 70.0, &wobble(24, 1))?;
        let f = fill(&area(shape.clone(), density, 11)?, &fp2, &Mask::default(), &limits, &budget, &threads)?;
        items.push(fill_item(shape.clone(), LAND));
        items.push(ink(shape, 0.6, INK));
        dots(&f.placed, by_mix, &mut items)?;
        frame(o, &mut items)?;
    }
    // 3: a mix weighted 1 : 3 : 9.
    let o = panel(2);
    let shape = blob(o, 100.0, 100.0, 70.0, &wobble(24, 2))?;
    let a = FillArea { mix: mix(3, &[1, 3, 9])?, ..area(shape.clone(), 1.0, 12)? };
    let f = fill(&a, &[Mu(FOOTPRINT); 3], &Mask::default(), &limits, &budget, &threads)?;
    items.push(fill_item(shape.clone(), LAND));
    items.push(ink(shape, 0.6, INK));
    dots(&f.placed, by_mix, &mut items)?;
    frame(o, &mut items)?;
    // 4: full edge falloff.
    let o = panel(3);
    let shape = blob(o, 100.0, 100.0, 70.0, &wobble(24, 1))?;
    let a = FillArea { edge_falloff: 1.0, ..area(shape.clone(), 1.0, 11)? };
    let f = fill(&a, &fp2, &Mask::default(), &limits, &budget, &threads)?;
    items.push(fill_item(shape.clone(), LAND));
    items.push(ink(shape, 0.6, INK));
    dots(&f.placed, by_mix, &mut items)?;
    frame(o, &mut items)?;
    // 5: a hole kept clear.
    let o = panel(4);
    let shape = rect(pt(o, 20.0, 20.0), pt(o, 180.0, 180.0))?;
    let hole = blob(o, 95.0, 105.0, 38.0, &wobble(16, 5))?;
    let avoid = [hole.clone()];
    let f = fill(&area(shape.clone(), 1.0, 13)?, &fp2, &Mask { land: None, avoid: &avoid, stands: &[], hulls: &[] }, &limits, &budget, &threads)?;
    items.push(fill_item(shape.clone(), LAND));
    items.push(fill_item(hole.clone(), SEA));
    items.push(ink(hole, 0.6, INK));
    items.push(ink(shape, 0.6, INK));
    dots(&f.placed, by_mix, &mut items)?;
    frame(o, &mut items)?;
    // 6: a spray along a curve, kept on land: the sea is open on the right.
    let o = panel(5);
    items.push(fill_item(rect(pt(o, 1.0, 1.0), pt(o, CELL as f64 - 1.0, CELL as f64 - 1.0))?, SEA));
    let land = blob(o, 82.0, 100.0, 58.0, &wobble(40, 6))?;
    items.push(fill_item(land.clone(), LAND));
    items.push(ink(land.clone(), 0.6, INK));
    let spine: Vec<GridPoint> = (0..=60)
        .map(|k| {
            let t = k as f64 / 60.0;
            let (sin, _) = canon_sin_cos(t * 1.5);
            pt(o, 20.0 + 165.0 * t, 100.0 + 45.0 * sin)
        })
        .collect();
    let sp = Spray {
        mix: mix(2, &[2, 1])?,
        spacing: Mu(6.0),
        half_width: Mu(16.0),
        density: 0.9,
        size: [SCALE_ONE * 6 / 10, SCALE_ONE],
        rotation: [0, u16::MAX],
        flip: true,
        edge_falloff: 0.6,
        keep_on_land: true,
        seed: Seed(14),
    };
    let f = spray(&spine, &sp, &fp2, &Mask { land: Some(&land), avoid: &[], stands: &[], hulls: &[] }, &limits, &budget)?;
    for w in spine.windows(2) {
        // The spine as a chain of small dots.
        items.push(fill_item(dot(w[0], 0.5)?, GUIDE));
    }
    dots(&f.placed, by_mix, &mut items)?;
    frame(o, &mut items)?;
    // 7, 8: an edit and what re-deriving keeps.
    let n = 18;
    let w = wobble(n, 8);
    let ring = |o: GridPoint, edit: bool| -> Result<MultiPolygon, Error> {
        region(
            (0..n)
                .map(|i| {
                    let (sin, cos) = canon_sin_cos(i as f64 / n as f64);
                    let r = 72.0 * (1.0 + w[i])
                        + if edit && i == 2 {
                            22.0
                        } else if edit && i == 11 {
                            -30.0
                        } else {
                            0.0
                        };
                    pt(o, 100.0 + r * cos, 100.0 + r * sin)
                })
                .collect(),
        )
    };
    let (o7, o8) = (panel(6), panel(7));
    let before = FillArea { edge_falloff: 0.4, ..area(ring(o7, false)?, 1.0, 15)? };
    let old = fill(&before, &fp2, &Mask::default(), &limits, &budget, &threads)?;
    items.push(fill_item(before.shape.clone(), LAND));
    items.push(ink(before.shape.clone(), 0.6, INK));
    dots(&old.placed, |_| KEPT, &mut items)?;
    frame(o7, &mut items)?;
    // The same instances and edit, shifted into panel 8 so the two sit side by side.
    let shift = o8.x - o7.x;
    let after = FillArea { shape: ring(o7, true)?, ..before.clone() };
    let new = fill(&after, &fp2, &Mask::default(), &limits, &budget, &threads)?;
    let existing: Vec<Existing> = old
        .placed
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            Some(Existing {
                id: fantasymapcraft_base::ObjectId::from_raw(i as u64 + 1)?,
                slot: p.slot,
                choice: p.choice.clone(),
                xform: p.xform,
                placement: PlacementOverrides::default(),
            })
        })
        .collect();
    let plan = rederive(&new, &existing, Mu(before.spacing_mu), &budget)?;
    let moved = |p: &Placed| {
        let mut p = p.clone();
        p.xform.x += shift;
        p
    };
    let shape8 = ring(o8, true)?;
    items.push(fill_item(shape8.clone(), LAND));
    items.push(ink(ring(o8, false)?, 0.3, GONE));
    items.push(ink(shape8, 0.6, INK));
    let by_id = |id| existing.iter().find(|e| e.id == id).zip(old.placed.iter().find(|p| existing.iter().any(|e| e.id == id && e.slot == p.slot)));
    let kept: Vec<Placed> = plan.keep.iter().filter_map(|id| by_id(*id)).map(|(_, p)| moved(p)).collect();
    let fresh: Vec<Placed> = plan.create.iter().chain(plan.update.iter().map(|(_, p)| p)).map(moved).collect();
    for id in &plan.remove {
        if let Some((_, p)) = by_id(*id) {
            items.push(fill_item(dot(moved(p).xform.point(), 0.6)?, GONE));
        }
    }
    dots(&kept, |_| KEPT, &mut items)?;
    dots(&fresh, |_| NEW, &mut items)?;
    frame(o8, &mut items)?;
    eprintln!(
        "edit: {} before, {} kept, {} updated, {} created, {} removed",
        old.placed.len(),
        plan.keep.len(),
        plan.update.len(),
        plan.create.len(),
        plan.remove.len()
    );
    Ok((DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL)?, area_rect))
}

/// A PNG gathered in memory.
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

/// Fills of a square at four densities and sizes, timed: one worker and eight.
fn timing() -> Result<(), Error> {
    let (limits, budget) = (Limits::default(), ScatterBudget { max_cells: 1 << 20, max_instances: 1 << 20, ..ScatterBudget::default() });
    for (side, density) in [(300.0, 1.0), (500.0, 1.0), (1000.0, 1.0), (1000.0, 0.3), (1600.0, 1.0)] {
        let shape = blob(GridPoint::new(0, 0), side / 2.0, side / 2.0, side / 2.0, &wobble(64, 3))?;
        let a = FillArea { edge_falloff: 0.5, ..area(shape, density, 3)? };
        for workers in [1, 8] {
            let start = std::time::Instant::now();
            let f = fill(&a, &[Mu(FOOTPRINT), Mu(FOOTPRINT)], &Mask::default(), &limits, &budget, &Threads(workers))?;
            let took = start.elapsed();
            println!("side {side} mu, spacing 7, density {density}: {} instances, {workers} worker(s): {:.1} ms", f.placed.len(), took.as_secs_f64() * 1e3);
        }
    }
    // HP-05 §5.1: about 5,000 instances, one boundary vertex moved by one spacing.
    let w = wobble(64, 3);
    let shape = |moved: bool| {
        region(
            (0..64)
                .map(|i| {
                    let (sin, cos) = canon_sin_cos(i as f64 / 64.0);
                    let r = 330.0 * (1.0 + w[i] * 0.3) + if moved && i == 5 { 7.0 } else { 0.0 };
                    pt(GridPoint::new(0, 0), r * cos, r * sin)
                })
                .collect(),
        )
    };
    let a = FillArea { edge_falloff: 0.5, ..area(shape(false)?, 1.0, 3)? };
    let fp = [Mu(FOOTPRINT), Mu(FOOTPRINT)];
    let old = fill(&a, &fp, &Mask::default(), &limits, &budget, &Threads(8))?;
    let new = fill(&FillArea { shape: shape(true)?, ..a.clone() }, &fp, &Mask::default(), &limits, &budget, &Threads(8))?;
    let same = old.placed.iter().filter(|p| new.placed.contains(p)).count();
    println!(
        "locality: {} instances, one vertex moved by one spacing: {same} unchanged ({:.2} %)",
        old.placed.len(),
        100.0 * same as f64 / old.placed.len() as f64
    );
    // Re-deriving a large fill whose every instance is pinned, re-rolled: every one an obstacle.
    let big = FillArea { seed: Seed(4), ..area(blob(GridPoint::new(0, 0), 800.0, 800.0, 800.0, &wobble(64, 3))?, 1.0, 3)? };
    let old = fill(&big, &fp, &Mask::default(), &limits, &budget, &Threads(8))?;
    let pinned: Vec<Existing> = old
        .placed
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            Some(Existing {
                id: fantasymapcraft_base::ObjectId::from_raw(i as u64 + 1)?,
                slot: p.slot,
                choice: p.choice.clone(),
                xform: p.xform,
                placement: PlacementOverrides { pinned: true, ..PlacementOverrides::default() },
            })
        })
        .collect();
    let new = fill(&FillArea { seed: Seed(5), ..big.clone() }, &fp, &Mask::default(), &limits, &budget, &Threads(8))?;
    let start = std::time::Instant::now();
    let plan = rederive(&new, &pinned, Mu(big.spacing_mu), &budget)?;
    println!(
        "rederive: {} pinned against {} fresh: {:.1} ms ({} blocked, {} created)",
        pinned.len(),
        new.placed.len(),
        start.elapsed().as_secs_f64() * 1e3,
        plan.blocked,
        plan.create.len()
    );
    Ok(())
}

fn main() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--timing") {
        return timing();
    }
    let out = args.first().ok_or("usage: scatter_sheet <out.png> | --timing")?;
    let (list, area) = build()?;
    let px = |quanta: i64| u32::try_from(quanta * PX_PER_MU / QUANTA_PER_MU).unwrap_or(u32::MAX);
    let target = Target::raster(area, px(area.max().x - area.min().x), px(area.max().y - area.min().y))?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&list, target, &mut png, &CancelToken::new(), &NoProgress)?;
    std::fs::write(out, png.0)?;
    Ok(())
}
