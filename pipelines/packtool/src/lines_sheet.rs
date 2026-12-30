//! `lines`: the review sheet of `fantasymapcraft-lines` (R5 LI1, LI1b): eight rivers from the
//! river line tool's presets (D56), one preset at four seeds, and four route styles, drawn by
//! `render` the way the app draws; then each natural preset at three irregularities (D100).
//!
//! **Layout.** Four cells to a row, [`CELL_W`] × [`CELL_H`] map units each. Rows one to four
//! are LI1's sheet as it was, drawn by recipe version 1 (so they match it pixel for pixel). Rows
//! one and two hold the rivers ([`RIVERS`], in order): sea on the left, land to the right, the mouth step
//! just out in the sea and the steps running inland. The land is the cell less the river, so one
//! ink line follows the coast and both banks, and the mouth breaks the coast's ink. Each river's
//! steps are drawn over it as a thin red guide with a dot per step. Row three holds [`SEEDS`]:
//! one preset along the same steps at four seeds, to compare the meanders. Row four holds the
//! routes: two crossing roads (every casing below every fill), a road with a dashed centre line, a trail
//! and a sea route. Then a row per natural preset (one whose irregularity in [`RIVERS`] is not 0),
//! along its own steps at its own seed by the newest recipe at [`IRREGULARITIES`], with the
//! "crack" river of row one beside them. The PNG is drawn at [`PX_PER_MU`] pixels per map unit.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Quanta, Seed};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint, PathStyle, Target, ViewId};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean, disc};
use fantasymapcraft_lines::{DashPattern, LinesBudget, Mouth, RECIPE_VERSION, RiverPreset, RouteStyle, river, route};
use fantasymapcraft_pack::Colour;

use crate::Error;
use crate::out::Out;

/// A cell's width and height, in map units.
pub const CELL_W: i64 = 130;
pub const CELL_H: i64 = 100;
/// The PNG's pixels per map unit.
pub const PX_PER_MU: i64 = 6;
/// Where the sea ends in a river cell, in map units from its left edge.
const COAST: i64 = 18;

const SEA: Colour = Colour([0x9c, 0xc3, 0xd5, 255]);
const LAND: Colour = Colour([0xef, 0xe3, 0xc6, 255]);
const INK: Colour = Colour([0x3b, 0x2f, 0x22, 255]);
const CASING: Colour = Colour([0x5a, 0x46, 0x32, 255]);
const FILL: Colour = Colour([0xf8, 0xf0, 0xd8, 255]);
const DASH: Colour = Colour([0x6b, 0x4f, 0x2f, 255]);
const GUIDE: Colour = Colour([0xc0, 0x39, 0x2b, 255]);

/// The eight rivers: a name for the sheet's index, the preset (the newest recipe, natural
/// presets at [`NATURAL`] irregularity), and the steps inland from the mouth (map units within
/// the cell; the mouth is the first).
pub const RIVERS: [(&str, RiverPreset, &[[i64; 2]]); 8] = [
    ("calm", preset(3.0, 40.0, 6.0, 0.3, 0.1, 1, NATURAL), &[[12, 50], [70, 44], [122, 30]]),
    ("meandering", preset(9.0, 26.0, 6.0, 0.5, 0.2, 2, NATURAL), &[[12, 52], [60, 60], [120, 40]]),
    ("loops", preset(10.0, 20.0, 5.0, 0.6, 0.2, 3, NATURAL), &[[12, 50], [118, 50]]),
    ("crack", preset(4.0, 30.0, 9.0, 1.0, 1.0, 4, 0.0), &[[12, 46], [50, 36], [84, 58], [124, 18]]),
    ("estuary", preset(6.0, 45.0, 16.0, 0.8, 0.4, 5, NATURAL), &[[10, 50], [80, 50], [122, 70]]),
    ("brook", preset(3.0, 14.0, 2.5, 0.2, 0.5, 6, NATURAL), &[[12, 30], [56, 40], [90, 76], [124, 86]]),
    ("straight wedge", preset(0.0, 50.0, 8.0, 0.0, 0.0, 7, 0.0), &[[12, 50], [64, 30], [122, 30]]),
    ("long point", preset(7.0, 30.0, 7.0, 1.0, 0.3, 8, NATURAL), &[[12, 60], [122, 40]]),
];

/// The irregularity of the natural presets (D100).
pub const NATURAL: f64 = 0.6;

/// The irregularities each natural preset is drawn at below LI1's sheet.
pub const IRREGULARITIES: [f64; 3] = [0.3, 0.6, 1.0];

const fn preset(amplitude: f64, wavelength: f64, mouth_width: f64, taper: f64, jaggedness: f64, seed: u64, irregularity: f64) -> RiverPreset {
    RiverPreset {
        amplitude: Mu(amplitude),
        wavelength: Mu(wavelength),
        mouth_width: Mu(mouth_width),
        taper,
        jaggedness,
        seed: Seed(seed),
        irregularity,
        recipe: RECIPE_VERSION,
    }
}

/// `p` as recipe version 1 draws it (LI1's sheet).
const fn first(p: RiverPreset) -> RiverPreset {
    RiverPreset { irregularity: 0.0, recipe: 1, ..p }
}

/// The natural presets of [`RIVERS`], in order.
pub fn natural() -> impl Iterator<Item = &'static (&'static str, RiverPreset, &'static [[i64; 2]])> {
    RIVERS.iter().filter(|(_, p, _)| p.irregularity > 0.0)
}

/// The seed row: one preset (the "loops" river's) along one line, at four seeds.
pub const SEEDS: (RiverPreset, &[[i64; 2]], [u64; 4]) = (first(preset(10.0, 20.0, 5.0, 0.6, 0.2, 0, 0.0)), &[[12, 50], [118, 50]], [11, 12, 13, 14]);

/// The route cells: a name and the routes each holds, as (style, steps).
type RouteCell = (&'static str, &'static [(RouteStyle, &'static [[i64; 2]])]);
pub const ROUTES: [RouteCell; 4] = [
    ("crossing roads", &[(RouteStyle::ROAD, &[[8, 20], [60, 46], [122, 80]]), (RouteStyle::ROAD, &[[10, 84], [64, 52], [90, 30], [124, 16]])]),
    ("road with a centre line", &[(RouteStyle::HIGHWAY, &[[8, 70], [40, 30], [84, 62], [124, 24]])]),
    ("trail", &[(RouteStyle::TRAIL, &[[8, 30], [36, 70], [70, 40], [96, 76], [124, 50]])]),
    ("sea route", &[(RouteStyle::SEA_ROUTE, &[[8, 80], [50, 20], [124, 60]])]),
];

/// The step guide: a thin dashed red line.
const GUIDE_STYLE: RouteStyle = RouteStyle { casing: Mu(0.0), fill: Mu(0.0), dash: Some(DashPattern { width: Mu(0.25), on: Mu(1.0), off: Mu(0.8) }) };

/// The sheet: its display list over its area, and what each cell shows, in order.
#[derive(Debug)]
pub struct LinesSheet {
    pub list: DisplayList,
    pub area: GridRect,
    pub cells: Vec<(String, GridRect)>,
}

fn draw(e: impl std::fmt::Display) -> Error {
    Error::Draw(e.to_string())
}

fn q(mu: i64) -> i64 {
    mu * QUANTA_PER_MU
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

fn ink(region: MultiPolygon, width: i64, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Stroke { width: Quanta(width) }, paint: Paint::Solid(colour) }
}

fn rect(r: GridRect) -> Result<MultiPolygon, Error> {
    let (a, b) = (r.min(), r.max());
    let ring = Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], &Limits::default()).map_err(draw)?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// The guide over `steps`: a thin dashed line and a dot per step.
fn guide(steps: &[GridPoint], items: &mut Vec<Item>) -> Result<(), Error> {
    let (limits, budget) = (Limits::default(), LinesBudget::default());
    for d in route(steps, &GUIDE_STYLE, &limits, &budget).map_err(draw)?.dashes {
        items.push(fill(d.region, GUIDE));
    }
    for &p in steps {
        let dot = disc(p, Mu(0.7), Mu(0.05), 256, &limits).map_err(draw)?;
        items.push(fill(MultiPolygon::new([Polygon::new(dot, [])]), GUIDE));
    }
    Ok(())
}

/// The sheet (see the [module](self) docs).
pub fn build() -> Result<LinesSheet, Error> {
    let (limits, budget, boolean_budget) = (Limits::default(), LinesBudget::default(), BooleanBudget::default());
    let rows = 4 + natural().count() as i64;
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(q(4 * CELL_W), q(rows * CELL_H)));
    let mut items = vec![fill(rect(area)?, LAND)];
    let mut cells = Vec::new();
    let cell = |i: i64| {
        let o = GridPoint::new(q((i % 4) * CELL_W), q((i / 4) * CELL_H));
        (o, GridRect::new(o, GridPoint::new(o.x + q(CELL_W), o.y + q(CELL_H))))
    };
    let at = |o: GridPoint, p: &[i64; 2]| GridPoint::new(o.x + q(p[0]), o.y + q(p[1]));
    let seeded = SEEDS.2.map(|seed| (format!("seed {seed}"), RiverPreset { seed: Seed(seed), ..SEEDS.0 }, SEEDS.1));
    let rivers = RIVERS.iter().map(|(name, preset, steps)| ((*name).to_owned(), first(*preset), *steps)).chain(seeded);
    // Below LI1's sheet: each natural preset at each irregularity, then "crack".
    let crack = RIVERS.iter().find(|(name, _, _)| *name == "crack").map(|(name, p, steps)| ((*name).to_owned(), first(*p), *steps));
    let irregular = natural().flat_map(|(name, p, steps)| {
        IRREGULARITIES
            .iter()
            .map(move |&irregularity| (format!("{name}, irregularity {irregularity}"), RiverPreset { irregularity, ..*p }, *steps))
            .chain(crack.clone())
    });
    let routes_at = (RIVERS.len() + SEEDS.2.len()) as i64;
    let cell_of = |k: i64| if k < routes_at { k } else { k + ROUTES.len() as i64 };
    for (i, (name, preset, steps)) in (0i64..).zip(rivers.chain(irregular)) {
        let (o, bounds) = cell(cell_of(i));
        let steps: Vec<GridPoint> = steps.iter().map(|p| at(o, p)).collect();
        let r = river(&steps, Mouth::First, &preset, &limits, &budget).map_err(|e| Error::Draw(format!("river {name}: {e}")))?;
        // The cell is sea; the land is the land side less the river; one ink line round the land.
        let inset = GridRect::new(GridPoint::new(bounds.min().x + q(1), bounds.min().y + q(1)), GridPoint::new(bounds.max().x - q(1), bounds.max().y - q(1)));
        items.push(fill(rect(inset)?, SEA));
        let land_side = rect(GridRect::new(GridPoint::new(o.x + q(COAST), inset.min().y), inset.max()))?;
        let land = boolean(&land_side, &r.outline, BoolOp::Difference, &limits, &boolean_budget).map_err(draw)?;
        items.push(fill(land.clone(), LAND));
        items.push(ink(land, 300, INK));
        guide(&steps, &mut items)?;
        cells.push((name, bounds));
    }
    for (i, (name, routes)) in (routes_at..).zip(ROUTES.iter()) {
        let (o, bounds) = cell(i);
        let inset = GridRect::new(GridPoint::new(bounds.min().x + q(1), bounds.min().y + q(1)), GridPoint::new(bounds.max().x - q(1), bounds.max().y - q(1)));
        if routes.iter().any(|(s, _)| *s == RouteStyle::SEA_ROUTE) {
            items.push(fill(rect(inset)?, SEA));
        }
        let built = routes
            .iter()
            .map(|(style, steps)| {
                let steps: Vec<GridPoint> = steps.iter().map(|p| at(o, p)).collect();
                route(&steps, style, &limits, &budget).map_err(|e| Error::Draw(format!("route {name}: {e}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        // Every casing, then every fill, then every dash.
        for r in &built {
            if !r.casing.is_empty() {
                items.push(fill(r.casing.clone(), CASING));
            }
        }
        for r in &built {
            if !r.fill.is_empty() {
                items.push(fill(r.fill.clone(), FILL));
            }
        }
        for r in &built {
            for d in &r.dashes {
                items.push(fill(d.region.clone(), DASH));
            }
        }
        cells.push(((*name).to_owned(), bounds));
    }
    let list = DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL)?;
    Ok(LinesSheet { list, area, cells })
}

/// The sheet's files, `<out>/lines/sheet.svg` and `sheet.png`, through `out`'s checks.
pub fn write(sheet: &LinesSheet, out: &Out) -> Result<Vec<PathBuf>, Error> {
    let io = |path: &Path, e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let dir = out.dir(&out.path().join("lines"))?;
    let cancel = CancelToken::new();
    let svg = fantasymapcraft_render::svg::to_bytes(&sheet.list, sheet.area, &cancel, &NoProgress)?;
    let px = |quanta: i64| u32::try_from(quanta * PX_PER_MU / QUANTA_PER_MU).unwrap_or(u32::MAX);
    let size = sheet.area.max();
    let target = Target::raster(sheet.area, px(size.x - sheet.area.min().x), px(size.y - sheet.area.min().y))?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&sheet.list, target, &mut png, &cancel, &NoProgress)?;
    let mut written = Vec::new();
    for (name, bytes) in [("sheet.svg", svg), ("sheet.png", png.0)] {
        let path = out.file(&dir.join(name))?;
        std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
        written.push(path);
    }
    Ok(written)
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
