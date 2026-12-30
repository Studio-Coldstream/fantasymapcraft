//! The paper determinism scene and its hashes (R5-PA2): an island and a cape running off the page,
//! on two papers (fresh and plain; aged and ragged), drawn through the real list builder, so the
//! sheet's trim outline, its age tint and the clip of the map to its ragged edge are pinned on
//! every target the gate runs.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed, blake3};
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, InOrder, Lod, NoProgress, Output, Partition, Target, TargetKind, View, ViewId, Work, build_display_list,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, PackItemRef, PaperParams, PaperSheet, RefId};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::CpuBackend;

use super::lines::{land, poly};

// Leave `world.water` unfilled so the D166 sea does not cover the sheet and this golden pins
// the paper's age tint (R5-PA2).
const LOOK: &[u8] = br##"
id = "paper"
name = "Paper"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"
water_line = { distance = 1.5, width = 0.15 }

[styles."world.water"]
ink = "#3d6470"
"##;

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The two papers: fresh and plain, and aged and ragged.
pub fn papers() -> [(&'static str, PaperParams); 2] {
    [
        ("fresh", PaperParams { tint: 0.1, ..PaperParams::default() }),
        ("aged", PaperParams { age: 0.8, edge_jaggedness: 0.7, edge_wear: 0.6, tint: 0.5, ..PaperParams::default() }),
    ]
}

/// The scene on paper with `params`.
pub fn map(params: PaperParams) -> Map {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([6; 16]),
        kind: MapKind::World,
        title: "Paper".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(64 << 10, 64 << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let island = poly(&[(6.0, 8.0), (40.0, 5.0), (52.0, 20.0), (45.0, 44.0), (24.0, 50.0), (8.0, 40.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, island), &mut bk).unwrap();
    let cape = poly(&[(48.0, 52.0), (70.0, 40.0), (70.0, 70.0), (40.0, 70.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, cape), &mut bk).unwrap();
    let sheet = PaperSheet {
        id: ObjectId::from_raw(1000).unwrap(),
        preset: PackItemRef { pack: RefId::new("golden").unwrap(), id: RefId::new("paper").unwrap() },
        // `paper` v1: old papers keep their look, so this golden holds for v1 whatever comes later.
        recipe_version: 1,
        params,
        seed: Seed(13),
        surface: None,
    };
    map.with_paper(Some(sheet)).unwrap()
}

/// The golden file's content: per paper, the BLAKE3 of the list's `Debug` text, of the raster's
/// premultiplied pixels and of the SVG document, one per line.
pub fn hashes() -> String {
    let look = fantasymapcraft_derive::pack::read_look(LOOK, &fantasymapcraft_derive::pack::PackLimits::default()).unwrap();
    let packs: [Arc<fantasymapcraft_derive::pack::Pack>; 0] = [];
    let mut out = String::new();
    for (name, params) in papers() {
        let map = map(params);
        let area = map.meta().extent;
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let dl = build_display_list(
            View { id: ViewId(1), map: &map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder },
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
        out.push_str(&format!("{name} list {}\n{name} raster {}\n{name} svg {}\n", hex(format!("{dl:?}").as_bytes()), hex(pixels.rgba()), hex(&svg)));
    }
    out
}
