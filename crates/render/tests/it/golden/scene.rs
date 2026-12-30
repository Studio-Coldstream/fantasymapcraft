//! The determinism scene and its hashes, self-contained so a probe built for another target (a
//! wasm module run outside `cargo test`) can include this file and compare the same hashes.
//!
//! Slanted fills over several bands, a translucent clipped group, a translucent fill and a
//! stroke: every path the rasteriser, the SVG writer and the PNG encoder take.

use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, Quanta, blake3};
use fantasymapcraft_derive::{Backend, CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Opacity, Output, Paint, PathStyle, Target, TargetKind, ViewId};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_render::{CpuBackend, Raster, write_png, write_png_within};

fn region(points: &[(i64, i64)]) -> Arc<MultiPolygon> {
    let ring = Ring::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    Arc::new(MultiPolygon::new([Polygon::new(ring, [])]))
}

fn solid(geom: Arc<MultiPolygon>, rgba: [u8; 4]) -> Item {
    Item::Path { geom, style: PathStyle::Fill, paint: Paint::Solid(Colour(rgba)) }
}

/// 300 × 1200 pixels of 16 quanta, so three bands.
pub fn area() -> GridRect {
    GridRect::new(GridPoint::new(0, 0), GridPoint::new(4800, 19200))
}

pub fn scene() -> DisplayList {
    let mut defs = Defs::default();
    let clip = defs.add_clip(region(&[(0, 1600), (4800, 1600), (4800, 17600), (0, 17600)])).unwrap();
    let land = region(&[(53, 83), (4645, 979), (4005, 19043), (115, 11203), (2001, 7007)]);
    let water = region(&[(1001, 2003), (3907, 5011), (777, 16111)]);
    let items = vec![
        solid(region(&[(0, 0), (4800, 0), (4800, 19200), (0, 19200)]), [240, 230, 210, 255]),
        Item::Group {
            layer: CoreKind::WorldLand,
            object: None,
            consequence: false,
            opacity: Opacity::new(0.7).unwrap(),
            clip: Some(clip),
            items: vec![solid(land.clone(), [60, 140, 60, 255])],
        },
        solid(water, [40, 80, 180, 170]),
        Item::Path { geom: land, style: PathStyle::Stroke { width: Quanta(55) }, paint: Paint::Solid(Colour([20, 20, 20, 200])) },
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
    let (w, h) = (300, 1200);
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

/// The scene's PNG drawn through the adaptive bands, with an allowance just short of what whole
/// bands need, so at least one band is drawn in thinner parts: its bytes, and whether it was cut.
pub fn png_in_thin_parts() -> (Vec<u8>, bool) {
    let dl = scene();
    let target = Target::raster(area(), 300, 1200).unwrap();
    let raster = Raster::prepare(&dl, target, &CancelToken::new(), &NoProgress).unwrap();
    let whole = raster.plan(u64::MAX, 0, &CancelToken::new(), &NoProgress).unwrap();
    let allowance = whole.most - 1;
    let cut = raster.plan(allowance, 0, &CancelToken::new(), &NoProgress).map(|p| p.bands.iter().any(|b| b.len() > 1)).unwrap_or(false);
    let mut png = Bytes(Vec::new());
    // `write_png_within` adds the encoder's bytes to every part: allow for them too.
    let encoder = 3 * (300 * 4 + 1) + 4096 + fantasymapcraft_render::ENCODER_SMALL;
    write_png_within(&dl, target, &mut png, &fantasymapcraft_base::parallel::Threads(2), &CancelToken::new(), &NoProgress, allowance + encoder).unwrap();
    (png.0, cut)
}

/// The BLAKE3 of `bytes`, as the golden file writes it.
pub fn hash(bytes: &[u8]) -> String {
    hex(bytes)
}
