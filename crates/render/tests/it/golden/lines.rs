//! The lines determinism scene and its hashes (R5-LI3): an island with its water line, a river
//! whose mouth breaks it, a dashed road and two realms sharing a border, drawn through the real
//! list builder, so the rivers' recipe, the routes' dashes, the mouth's cut and the realms' areas
//! and borders (their booleans and `lines`' bands) are pinned on every target the gate runs.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, Seed, blake3};
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
use fantasymapcraft_derive::{Backend, Budget, CancelToken, Lod, NoProgress, Output, Partition, Target, TargetKind, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, DashPattern, Line, LineEnd, LineShape, LineSide, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload, Realm, RefId,
    RiverPreset, RouteClass, RouteStyle,
};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_render::CpuBackend;

const LOOK: &[u8] = br##"
id = "lines"
name = "Lines"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"
water_line = { distance = 1.5, width = 0.15 }

[styles."world.water"]
fill = "#9fb8b0"
ink = "#3d6470"

[styles."world.places"]
fill = "#f4ecd8"
ink = "#4a3a2a"

[styles."world.realms"]
ink = "#5a4632"
"##;

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn p(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * 1024.0) as i64, (y * 1024.0) as i64)
}

pub fn poly(points: &[(f64, f64)]) -> MultiPolygon {
    MultiPolygon::new([Polygon::new(Ring::new(points.iter().map(|&(x, y)| p(x, y)), &Limits::default()).unwrap(), [])])
}

pub fn land(bk: &mut Bookkeeping, body: MultiPolygon) -> ObjectContent {
    let entry = bk.ids.allocate().unwrap();
    let spans = body
        .rings()
        .map(|r| {
            (0..r.points().len())
                .map(|i| OwnerSpan { from: r.points()[i], interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill =
        PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    ObjectContent::new(
        "Land",
        Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline } },
    )
}

fn line(shape: LineShape, steps: &[(f64, f64)], ends: [LineEnd; 2]) -> ObjectContent {
    ObjectContent::new(
        "Line",
        Payload::Line(Line {
            shape,
            steps: steps.iter().map(|&(x, y)| p(x, y)).collect(),
            seed: Seed(21),
            ends,
            junctions: Vec::new(),
            houses: None,
            bridges: None,
        }),
    )
}

fn map() -> Map {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([5; 16]),
        kind: MapKind::World,
        title: "Lines".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(64 << 10, 64 << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let island = poly(&[(6.0, 8.0), (40.0, 5.0), (58.0, 20.0), (55.0, 50.0), (30.0, 58.0), (8.0, 44.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, island), &mut bk).unwrap();
    let preset = RiverPreset { amplitude_mu: 2.5, wavelength_mu: 9.0, mouth_width_mu: 2.5, taper: 0.5, jaggedness: 0.4, irregularity: 0.6, bank_mu: None };
    let river = LineShape::River { preset, mouth: LineSide::Last, recipe_version: 2 };
    let (map, _) = map
        .with_new_object(CoreKind::WorldWater, None, line(river, &[(20.0, 20.0), (35.0, 30.0), (57.5, 36.0)], [LineEnd::Free, LineEnd::Coast]), &mut bk)
        .unwrap();
    let road = LineShape::Route {
        curve: None,
        class: RouteClass::Road,
        style: RouteStyle { casing_mu: 2.2, fill_mu: 1.5, dash: Some(DashPattern { width_mu: 0.25, on_mu: 1.2, off_mu: 0.9 }) },
    };
    let (map, _) = map
        .with_new_object(CoreKind::WorldPlaces, None, line(road, &[(10.0, 40.0), (25.0, 45.0), (45.0, 14.0)], [LineEnd::Free, LineEnd::Free]), &mut bk)
        .unwrap();
    let realm =
        |colour: &str, intent: MultiPolygon| ObjectContent::new("Realm", Payload::Realm(Realm { colour: RefId::new(colour).unwrap(), parent: None, intent }));
    let cut = [(30.0, -5.0), (27.5, 31.25), (33.0, 70.0)];
    let west: Vec<(f64, f64)> = [(-5.0, 70.0), (-5.0, -5.0)].into_iter().chain(cut).collect();
    let east: Vec<(f64, f64)> = [(70.0, -5.0), (70.0, 70.0)].into_iter().chain(cut.into_iter().rev()).collect();
    let (map, _) = map.with_new_object(CoreKind::WorldRealms, None, realm("realm_1", poly(&west)), &mut bk).unwrap();
    map.with_new_object(CoreKind::WorldRealms, None, realm("realm_2", poly(&east)), &mut bk).unwrap().0
}

/// The golden file's content: the BLAKE3 of the list's `Debug` text, of the raster's premultiplied
/// pixels and of the SVG document, one per line.
pub fn hashes() -> String {
    let map = map();
    let look = fantasymapcraft_derive::pack::read_look(LOOK, &fantasymapcraft_derive::pack::PackLimits::default()).unwrap();
    let area = map.meta().extent;
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let packs: [Arc<fantasymapcraft_derive::pack::Pack>; 0] = [];
    let dl = build_display_list(
        View { id: ViewId(1), map: &map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look,
        Lod::FULL,
        area,
        &Partition::none(),
        &mut work,
    )
    .unwrap()
    .list;
    let pixels = match CpuBackend.render(&dl, Target::raster(area, 256, 256).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Pixels(p) => p,
        _ => panic!("not pixels"),
    };
    let svg = match CpuBackend.render(&dl, Target::vector(area, TargetKind::Svg).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Document { bytes, .. } => bytes,
        _ => panic!("not a document"),
    };
    format!("list {}\nraster {}\nsvg {}\n", hex(format!("{dl:?}").as_bytes()), hex(pixels.rgba()), hex(&svg))
}
