//! Integration tests of `fantasymapcraft-derive` (one binary, AGENTS.md rule 30).
//!
//! The pack and look texts below are our own, written for these tests.

mod absent;
mod biomes;
mod bridges;
mod cache;
mod coast;
mod crossings;
mod finish;
mod given;
mod graph;
mod ground;
mod instances;
mod labels;
mod layers;
mod lines;
mod list;
mod mouths;
mod order;
mod outdoors;
mod painted;
mod paper;
mod places;
mod realms;
mod refit;
mod stipple;
mod surfaces;
mod travel_grid;
mod wall_plans;

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed};
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
use fantasymapcraft_derive::{Budget, Built, CancelToken, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, Folds, Map, MapKind, MapMeta, ObjectContent, PackItemRef, PaintedKind, PaperParams, PaperSheet, Payload, RefId,
};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Look, Pack, PackLimits, read_look};

pub const MANIFEST: &str = r#"
format = 1
id = "test-derive"
version = 1
name = "Derive test pack"
licence = "MIT OR Apache-2.0"
modes = ["world"]
"#;

/// A World look with fills for paper, land and water.
pub const LOOK: &str = r##"
id = "plain"
name = "Plain"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"

[styles."world.water"]
fill = "#9fb8b0"
"##;

pub fn look(text: &str) -> Look {
    read_look(text.as_bytes(), &PackLimits::default()).unwrap()
}

pub fn pack() -> Pack {
    Pack::load(&[("pack.toml", MANIFEST.as_bytes()), ("looks/plain.toml", LOOK.as_bytes())], &PackLimits::default()).unwrap()
}

pub fn extent() -> GridRect {
    GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(1 << 20, 1 << 20))
}

pub fn new_map(bk: &mut Bookkeeping) -> Map {
    let meta = MapMeta {
        id: MapId::from_bytes([7; 16]),
        kind: MapKind::World,
        title: "Untitled".into(),
        extent: extent(),
        seed: Seed(42),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    Map::new(meta, bk).unwrap()
}

pub fn with_paper(map: &Map, bk: &mut Bookkeeping) -> Map {
    let sheet = PaperSheet {
        id: bk.ids.allocate().unwrap(),
        preset: PackItemRef { pack: RefId::new("test-derive").unwrap(), id: RefId::new("plain").unwrap() },
        recipe_version: 1,
        params: PaperParams { age: 0.4, folds: Folds { cols: 1, rows: 1 }, ..PaperParams::default() },
        seed: Seed(5),
        surface: None,
    };
    map.with_paper(Some(sheet)).unwrap()
}

/// A square region of `side` quanta at (`x`, `y`), painted as one polygon fill.
pub fn square(bk: &mut Bookkeeping, x: i64, y: i64, side: i64) -> ObjectContent {
    region(bk, MultiPolygon::new([Polygon::new(square_ring(x, y, side), [])]))
}

pub fn square_ring(x: i64, y: i64, side: i64) -> Ring {
    Ring::new([(x, y), (x + side, y), (x + side, y + side), (x, y + side)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap()
}

/// A region with this body, painted as one polygon fill.
pub fn region(bk: &mut Bookkeeping, body: MultiPolygon) -> ObjectContent {
    region_with(bk, body, "land.fill")
}

/// A region with this body, painted as one polygon fill with `brush`.
pub fn region_with(bk: &mut Bookkeeping, body: MultiPolygon, brush: &str) -> ObjectContent {
    let entry = bk.ids.allocate().unwrap();
    let spans = body
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .enumerate()
                .map(|(i, &from)| OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill = PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new(brush).unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted })
}

pub fn add(map: &Map, core: CoreKind, content: ObjectContent, bk: &mut Bookkeeping) -> (Map, ObjectId) {
    map.with_new_object(core, None, content, bk).unwrap()
}

/// The list of `map` in `look`, full detail, over `region`, cut at `partition`.
pub fn build_in(map: &Map, look: &Look, region: GridRect, partition: &Partition) -> Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    build_display_list(
        View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        look,
        Lod::FULL,
        region,
        partition,
        &mut work,
    )
    .unwrap()
}

/// The list of `map` under view `view` in the test look, as the cached derivation builds it.
pub fn build_view(map: &Map, view: ViewId) -> Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    build_display_list(
        View { id: view, map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(LOOK),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    )
    .unwrap()
}

pub fn build(map: &Map, look: &Look) -> Built {
    build_in(map, look, extent(), &Partition::none())
}
