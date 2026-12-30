//! The instance determinism scene and its hashes (R4-R1a), self-contained like `scene.rs`: two
//! symbols placed turned, scaled and mirrored, filled, stroked open and closed, one part in a
//! pattern, one role unpainted, and a placeholder, over two bands.

use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, Quanta, blake3};
use fantasymapcraft_derive::pack::{Colour, Geometry, ItemId, Line, Mode, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart, View};
use fantasymapcraft_derive::{
    Backend, CancelToken, Defs, DisplayList, Item, Lod, Missing, NoProgress, Output, Paint, Pattern, Placeholder, RolePaints, Target, TargetKind, ViewId, Xform,
};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_render::{CpuBackend, write_png};

fn region(points: &[(i64, i64)]) -> MultiPolygon {
    let ring = Ring::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

fn part(role: Role, geometry: Geometry) -> SymbolPart {
    SymbolPart { role, kind: PartKind::Fill, geometry }
}

fn line(points: &[(i64, i64)], closed: bool) -> Geometry {
    Geometry::Line(Line::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect(), closed).unwrap())
}

fn symbol(id: &str, w: i64, h: i64, parts: Vec<SymbolPart>) -> Arc<Symbol> {
    let info = SymbolInfo {
        id: ItemId::new(id).unwrap(),
        mode: Mode::World,
        slot: SlotId::new("terrain.hill").unwrap(),
        variant_group: None,
        weight: 1,
        view: View::Oblique,
        default_size: w,
    };
    let footprint = region(&[(0, 0), (w, 0), (w, h), (0, h)]).polygons()[0].clone();
    Arc::new(Symbol::new(info, GridPoint::new(w, h), GridPoint::new(w / 2, h), footprint, parts).unwrap())
}

/// 200 × 800 pixels of 16 quanta, so two bands.
pub fn area() -> GridRect {
    GridRect::new(GridPoint::new(0, 0), GridPoint::new(3200, 12800))
}

pub fn scene() -> DisplayList {
    let mut defs = Defs::default();
    let hill = defs
        .add_symbol(symbol(
            "hill",
            1600,
            900,
            vec![
                part(Role::Ground, Geometry::Fill(region(&[(0, 900), (1600, 900), (1150, 250), (800, 0), (450, 250)]))),
                part(Role::Shade, Geometry::Fill(region(&[(800, 0), (1150, 250), (1600, 900), (800, 900)]))),
                part(Role::Ink, line(&[(0, 900), (450, 250), (800, 0), (1150, 250), (1600, 900)], false)),
            ],
        ))
        .unwrap();
    let house = defs
        .add_symbol(symbol(
            "house",
            800,
            800,
            vec![
                part(Role::Settlement, Geometry::Fill(region(&[(100, 300), (400, 0), (700, 300), (700, 800), (100, 800)]))),
                part(Role::Ink, line(&[(100, 300), (400, 0), (700, 300), (700, 800), (100, 800)], true)),
            ],
        ))
        .unwrap();
    let ghost = defs.add_placeholder(Placeholder::new(GridPoint::new(700, 500), "golden/missing", Missing::Refused).unwrap()).unwrap();
    let hatch = Pattern::new(
        GridPoint::new(96, 96),
        Some(Colour([250, 245, 230, 255])),
        vec![(Arc::new(region(&[(0, 0), (96, 0), (96, 20), (0, 20)])), Colour([90, 60, 30, 255]))],
    )
    .unwrap();
    let hatch = defs.add_pattern(Arc::new(hatch)).unwrap();
    let ink = Paint::Solid(Colour([40, 30, 20, 230]));
    let colour = Arc::new(
        RolePaints::new(
            Mode::World,
            [
                (Role::Ground, Paint::Solid(Colour([216, 196, 154, 255]))),
                (Role::Shade, Paint::Solid(Colour([185, 156, 106, 200]))),
                (Role::Ink, ink),
                (Role::Settlement, Paint::Solid(Colour([180, 70, 50, 255]))),
            ],
            Quanta(48),
        )
        .unwrap(),
    );
    // The shade in a pattern; the settlement unpainted.
    let print = Arc::new(
        RolePaints::new(
            Mode::World,
            [(Role::Ground, Paint::Solid(Colour([255, 255, 255, 255]))), (Role::Shade, Paint::Pattern(hatch)), (Role::Ink, ink)],
            Quanta(80),
        )
        .unwrap(),
    );
    let x = |m: [f64; 6]| Xform::new(m).unwrap();
    let items = vec![
        Item::Instance { symbol: hill, xform: x([1.0, 0.0, 0.0, 1.0, 200.0, 300.0]), paints: colour.clone() },
        Item::Instance { symbol: hill, xform: x([1.5, 0.0, 0.0, 1.5, 700.0, 2000.0]), paints: print.clone() },
        Item::Instance { symbol: hill, xform: x([-0.8, 0.6, 0.6, 0.8, 2900.0, 4500.0]), paints: colour.clone() },
        Item::Instance { symbol: house, xform: x([0.0, 1.25, -1.25, 0.0, 2400.0, 6100.0]), paints: colour.clone() },
        Item::Instance { symbol: house, xform: x([-1.0, 0.0, 0.0, 1.0, 1500.0, 7800.0]), paints: print.clone() },
        Item::Instance { symbol: ghost, xform: x([2.0, 0.0, 0.0, 2.0, 600.0, 9600.0]), paints: colour.clone() },
        Item::Instance { symbol: hill, xform: x([1.7, 0.0, 0.0, 1.7, 300.0, 11000.0]), paints: print },
    ];
    DisplayList::new(items, defs, ViewId(1), Lod::FULL).unwrap()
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

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The golden file's content: the BLAKE3 of the raster's premultiplied pixels, of the SVG
/// document and of the PNG file, one per line.
pub fn hashes() -> String {
    let dl = scene();
    let (w, h) = (200, 800);
    let pixels = match CpuBackend.render(&dl, Target::raster(area(), w, h).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Pixels(p) => p,
        _ => panic!("not pixels"),
    };
    let svg = match CpuBackend.render(&dl, Target::vector(area(), TargetKind::Svg).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Document { bytes, .. } => bytes,
        _ => panic!("not a document"),
    };
    let mut png = Bytes(Vec::new());
    write_png(&dl, Target::raster(area(), w, h).unwrap(), &mut png, &CancelToken::new(), &NoProgress).unwrap();
    format!("raster {}\nsvg {}\npng {}\n", hex(pixels.rgba()), hex(&svg), hex(&png.0))
}
