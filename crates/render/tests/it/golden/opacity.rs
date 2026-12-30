//! The layer opacity determinism scene and its hashes (R5-LO1): an island in an opaque layer, and
//! above it two overlapping areas in a user layer at 50 %, drawn through the real list builder,
//! so the composed layer's group (one group at its opacity, its objects at full strength inside)
//! is pinned on every target the gate runs, in the raster and in SVG.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, Seed, blake3};
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, DisplayList, InOrder, Lod, NoProgress, Output, Partition, Target, TargetKind, View, ViewId, Work, build_display_list,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::CpuBackend;

use super::lines::{land, poly};

const LOOK: &[u8] = br##"
id = "opacity"
name = "Opacity"
mode = "world"

[styles."world.land"]
fill = "#8a6a3a"
"##;

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The scene with the user layer at `opacity` percent.
pub fn map(opacity: u8) -> Map {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([8; 16]),
        kind: MapKind::World,
        title: "Opacity".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(64 << 10, 64 << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let island = poly(&[(4.0, 30.0), (60.0, 30.0), (60.0, 60.0), (4.0, 60.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, island), &mut bk).unwrap();
    let (map, wash) = map.with_new_node(CoreKind::WorldLand, None, "Wash", false, &mut bk).unwrap();
    let west = poly(&[(8.0, 8.0), (40.0, 8.0), (40.0, 48.0), (8.0, 48.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, Some(wash), land(&mut bk, west), &mut bk).unwrap();
    let east = poly(&[(24.0, 16.0), (56.0, 16.0), (56.0, 52.0), (24.0, 52.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, Some(wash), land(&mut bk, east), &mut bk).unwrap();
    map.with_node_opacity(wash, opacity).unwrap()
}

/// The list of `map` over its extent, in this scene's look.
pub fn list(map: &Map) -> DisplayList {
    let look = fantasymapcraft_derive::pack::read_look(LOOK, &fantasymapcraft_derive::pack::PackLimits::default()).unwrap();
    let packs: [Arc<fantasymapcraft_derive::pack::Pack>; 0] = [];
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    build_display_list(
        View { id: ViewId(1), map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder },
        &look,
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut work,
    )
    .unwrap()
    .list
}

/// `dl` over the scene's extent as an SVG document.
pub fn svg(dl: &DisplayList) -> String {
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(64 << 10, 64 << 10));
    match CpuBackend.render(dl, Target::vector(area, TargetKind::Svg).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Document { bytes, .. } => String::from_utf8(bytes).unwrap(),
        _ => panic!("not a document"),
    }
}

/// The golden file's content: the BLAKE3 of the list's `Debug` text, of the raster's premultiplied
/// pixels and of the SVG document, one per line, with the layer at 50 %.
pub fn hashes() -> String {
    let map = map(50);
    let dl = list(&map);
    let pixels = match CpuBackend.render(&dl, Target::raster(map.meta().extent, 256, 256).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Pixels(p) => p,
        _ => panic!("not pixels"),
    };
    format!("list {}\nraster {}\nsvg {}\n", hex(format!("{dl:?}").as_bytes()), hex(pixels.rgba()), hex(svg(&dl).as_bytes()))
}
