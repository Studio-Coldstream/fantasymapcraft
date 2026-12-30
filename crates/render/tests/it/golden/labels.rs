//! The labels determinism scene and its hashes (R5-TE2): an island with a realm's name across it,
//! a river's name along a curve, a town's at a point and a name on a curve drawn right to left,
//! each with its halo, laid out by the real list builder in craft-fonts' stand-in faces, so
//! shaping, glyph outlines on the grid, curve smoothing and placement, halos and the drawing of
//! glyph runs are pinned on every target the gate runs (E5.4).

use fantasymapcraft_base::blake3;
use fantasymapcraft_derive::{Backend, CancelToken, NoProgress, Output, Target};
use fantasymapcraft_render::CpuBackend;

use crate::labels::{named_list, named_map, svg};

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The golden file's content: the BLAKE3 of the list's `Debug` text, of the raster's premultiplied
/// pixels and of the SVG document, one per line.
pub fn hashes() -> String {
    let map = named_map(true);
    let area = map.meta().extent;
    let dl = named_list(&map, area);
    let pixels = match CpuBackend.render(&dl, Target::raster(area, 256, 256).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Pixels(p) => p,
        _ => panic!("not pixels"),
    };
    format!("list {}\nraster {}\nsvg {}\n", hex(format!("{dl:?}").as_bytes()), hex(pixels.rgba()), hex(svg(&dl, area).as_bytes()))
}
