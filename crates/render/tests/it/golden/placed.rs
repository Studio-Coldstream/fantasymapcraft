//! The placed-symbol determinism scene and its hashes (R5-SC3): symbols placed on a map and drawn
//! through the real list builder, turned by angles that are not quarter turns, scaled and mirrored,
//! and a placeholder, so the builder's transforms (`base::canon`'s sines, its products and sums)
//! are pinned on every target the gate runs, not only the renderer's.

use fantasymapcraft_base::blake3;
use fantasymapcraft_derive::{Backend, CancelToken, NoProgress, Output, Target, TargetKind};
use fantasymapcraft_doc::Xform as Placement;
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::CpuBackend;

use crate::instances::{choice, placed_list, placed_map, placed_pack};

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The golden file's content: the BLAKE3 of the list's `Debug` text (every transform's bits, as
/// the shortest text that reads back to them), of the raster's premultiplied pixels and of the SVG
/// document, one per line.
pub fn hashes() -> String {
    let pack = placed_pack();
    let at = |x: i64, y: i64, rotation: u16, scale: u32, flip: bool| Placement { x, y, rotation, scale, flip };
    let map = placed_map(vec![
        (choice(&pack, Some("crag-a")), at(2048, 3072, 5461, SCALE_ONE * 3 / 2, true)),
        (choice(&pack, Some("crag-b")), at(6000, 2500, 12_345, SCALE_ONE * 3 / 4, false)),
        (choice(&pack, Some("crag-c")), at(3500, 7000, 60_001, SCALE_ONE * 5 / 4, true)),
        (choice(&pack, None), at(6500, 6500, 1000, SCALE_ONE, false)),
    ]);
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(8192, 8192));
    let dl = placed_list(&map, &pack, area);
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
