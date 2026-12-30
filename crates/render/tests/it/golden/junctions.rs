//! The road junction determinism scene and its hashes (R5-LI5b): a T across two layers, a road
//! through the junction in an opaque layer and one ending there from above in a layer at 60 %,
//! drawn through the real list builder, so the patch that joins them across the layers (the lower
//! fill under the upper casing, in the upper layer's group at its opacity) and the reverse patch
//! (the lower casing under the upper fill, in the lower layer, #196) are pinned on every target
//! the gate runs, in the raster and in SVG. Since #234 the patch has a strip past the upper casing,
//! under the lower fill.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, Seed, blake3};
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, InOrder, Lod, NoProgress, Output, Partition, Target, TargetKind, View, ViewId, Work, build_display_list,
};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, Junction, Line, LineEnd, LineShape, Map, MapKind, MapMeta, ObjectContent, Payload, RouteClass, RouteStyle, StepJunction,
};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::CpuBackend;

use super::lines::{land, poly};

const LOOK: &[u8] = br##"
id = "junctions"
name = "Junctions"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"

[styles."world.places"]
fill = "#f4ecd8"
ink = "#4a3a2a"
"##;

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn p(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * 1024.0) as i64, (y * 1024.0) as i64)
}

fn road(steps: &[(f64, f64)], at: u32, junction: fantasymapcraft_base::ObjectId) -> ObjectContent {
    let style = RouteStyle { casing_mu: 4.0, fill_mu: 2.4, dash: None };
    ObjectContent::new(
        "Road",
        Payload::Line(Line {
            shape: LineShape::Route { class: RouteClass::Road, style, curve: None },
            steps: steps.iter().map(|&(x, y)| p(x, y)).collect(),
            seed: Seed(3),
            ends: [LineEnd::Free, LineEnd::Free],
            junctions: vec![StepJunction { step: at, node: junction }],
            houses: None,
            bridges: None,
        }),
    )
}

fn map() -> Map {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([9; 16]),
        kind: MapKind::World,
        title: "Junctions".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(64 << 10, 64 << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let island = poly(&[(4.0, 4.0), (60.0, 4.0), (60.0, 60.0), (4.0, 60.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, island), &mut bk).unwrap();
    let (map, lower) = map.with_new_node(CoreKind::WorldPlaces, None, "Roads", false, &mut bk).unwrap();
    let (map, upper) = map.with_new_node(CoreKind::WorldPlaces, None, "Tracks", false, &mut bk).unwrap();
    let map = map.with_node_opacity(upper, 60).unwrap();
    let (map, j) = map
        .with_new_object(CoreKind::WorldPlaces, Some(lower), ObjectContent::new("Junction", Payload::Junction(Junction { at: p(32.0, 32.0) })), &mut bk)
        .unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldPlaces, Some(lower), road(&[(8.0, 32.0), (32.0, 32.0), (56.0, 32.0)], 1, j), &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldPlaces, Some(upper), road(&[(24.0, 56.0), (32.0, 32.0)], 1, j), &mut bk).unwrap();
    assert!(map.check_network().is_ok());
    map
}

/// The golden file's content: the BLAKE3 of the list's `Debug` text, of the raster's premultiplied
/// pixels and of the SVG document, one per line.
pub fn hashes() -> String {
    let map = map();
    let look = fantasymapcraft_derive::pack::read_look(LOOK, &fantasymapcraft_derive::pack::PackLimits::default()).unwrap();
    let packs: [Arc<fantasymapcraft_derive::pack::Pack>; 0] = [];
    let area = map.meta().extent;
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_display_list(
        View { id: ViewId(1), map: &map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder },
        &look,
        Lod::FULL,
        area,
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    // The scene is joined across its layers: a patch in the upper layer and a reverse patch in the
    // lower one: the 60 % road opens a mouth in the opaque one (D121), so nothing is said (#196).
    assert!(
        !built
            .notices
            .iter()
            .any(|n| matches!(n, fantasymapcraft_derive::Notice::JunctionOpacity { .. } | fantasymapcraft_derive::Notice::JunctionSeam { .. })),
        "{:?}",
        built.notices
    );
    let dl = built.list;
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
