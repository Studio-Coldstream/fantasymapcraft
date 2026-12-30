//! The R4-R1a specimen: a few fixture symbols as instances under two looks of one theme
//! (Parchment and Parchment print), then a placeholder for a symbol that is missing, drawn by
//! `render` to PNG and SVG. Every part keeps its geometry; only the paints of its roles change.
//! The print look paints forests with a stipple and the sea with water lines; packs name those
//! patterns by id only (FL1 defines them), so this example draws stand-ins of its own.
//!
//! `cargo run -p fantasymapcraft-render --example specimen -- <out folder>` writes
//! `specimen.png` and `specimen.svg` there.

use std::sync::Arc;

use fantasymapcraft_base::io::{Name, write_durable};
use fantasymapcraft_base::{Explain, Limits, QUANTA_PER_MU, Quanta};
use fantasymapcraft_derive::{
    Backend, CancelToken, Defs, DisplayList, Item, Lod, Missing, NoProgress, Output, Paint, PathStyle, Pattern, Placeholder, RolePaints, Target, TargetKind,
    ViewId, Xform,
};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, ItemId, Mode, PackLimits, Palette, Symbol, read_palette, read_symbol};
use fantasymapcraft_platform::fs::NativeDir;
use fantasymapcraft_render::CpuBackend;

type Error = Box<dyn std::error::Error>;

const PX_PER_MU: i64 = 24;
/// Each symbol is drawn this many times its default size.
const TIMES: i64 = 3;
const MARGIN: i64 = 2 * QUANTA_PER_MU;
/// How wide line parts are drawn, in quanta of a symbol's box.
const LINE: i64 = 160;

const SYMBOLS: [&str; 6] = [
    include_str!("../../pack/tests/packs/basic/symbols/hill.toml"),
    include_str!("../../tools/packs/dev-world/symbols/hill-a.toml"),
    include_str!("../../tools/packs/dev-world/symbols/mountain-a.toml"),
    include_str!("../../tools/packs/dev-world/symbols/tree-broadleaf.toml"),
    include_str!("../../tools/packs/dev-world/symbols/tree-conifer.toml"),
    include_str!("../../tools/packs/dev-world/symbols/town.toml"),
];
const PARCHMENT: &str = include_str!("../../pack/tests/packs/basic/palettes/parchment.toml");
const PRINT: &str = include_str!("../../pack/tests/packs/basic/palettes/parchment-print.toml");

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Result<MultiPolygon, Error> {
    let ring = Ring::new([(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default())?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// The stand-in patterns, in quanta of the space that uses them: a stipple of two dots per tile,
/// and level water lines.
fn patterns(defs: &mut Defs) -> Result<Vec<(ItemId, Paint)>, Error> {
    let ink = Colour([0x1a, 0x1a, 0x1a, 255]);
    let white = Some(Colour([255, 255, 255, 255]));
    let stipple = Pattern::new(GridPoint::new(480, 480), white, vec![(Arc::new(rect(60, 60, 170, 170)?), ink), (Arc::new(rect(300, 280, 410, 390)?), ink)])?;
    let lines = Pattern::new(GridPoint::new(640, 240), white, vec![(Arc::new(rect(0, 0, 640, 40)?), Colour([0x3a, 0x3a, 0x3a, 255]))])?;
    Ok(vec![
        (ItemId::new("stipple")?, Paint::Pattern(defs.add_pattern(Arc::new(stipple))?)),
        (ItemId::new("water-lines")?, Paint::Pattern(defs.add_pattern(Arc::new(lines))?)),
    ])
}

/// One row: the paper, every symbol in the look's paints, then a placeholder; its height.
fn row(
    top: i64,
    width: i64,
    symbols: &[(Arc<Symbol>, fantasymapcraft_derive::SymbolRef)],
    palette: &Palette,
    ghost: fantasymapcraft_derive::SymbolRef,
    patterns: &[(ItemId, Paint)],
    items: &mut Vec<Item>,
) -> Result<i64, Error> {
    let lookup = |id: &ItemId| patterns.iter().find(|(p, _)| p == id).and_then(|(_, paint)| if let Paint::Pattern(r) = paint { Some(*r) } else { None });
    let (paints, greyed) = RolePaints::from_palettes(Mode::World, Some(palette), None, Quanta(LINE), lookup)?;
    for role in greyed {
        eprintln!("{}: no stand-in for the pattern of {role}, drawn in its print grey", palette.name);
    }
    let paints = Arc::new(paints);
    // Each symbol `TIMES` its default size, anchors on one baseline.
    let scale = |s: &Symbol| (TIMES * s.info().default_size) as f64 / s.size().x as f64;
    let above = symbols.iter().map(|(s, _)| scale(s) * s.anchor().y as f64).fold(0.0, f64::max) as i64;
    let below = symbols.iter().map(|(s, _)| scale(s) * (s.size().y - s.anchor().y) as f64).fold(0.0, f64::max) as i64;
    let baseline = top + MARGIN + above;
    let height = above + below + 2 * MARGIN;
    let paper = palette.paint(fantasymapcraft_pack::Role::Paper).and_then(|p| if let fantasymapcraft_pack::Paint::Colour(c) = p { Some(*c) } else { None });
    items.push(Item::Path {
        geom: Arc::new(rect(0, top, width, top + height)?),
        style: PathStyle::Fill,
        paint: Paint::Solid(paper.unwrap_or(Colour([255, 255, 255, 255]))),
    });
    let mut x = MARGIN;
    for (symbol, r) in symbols {
        let s = scale(symbol);
        let (ax, ay) = (symbol.anchor().x as f64, symbol.anchor().y as f64);
        let w = TIMES * symbol.info().default_size;
        items.push(Item::Instance {
            symbol: *r,
            xform: Xform::new([s, 0.0, 0.0, s, x as f64 + w as f64 * ax / symbol.size().x as f64 - s * ax, baseline as f64 - s * ay])?,
            paints: paints.clone(),
        });
        x += w + MARGIN;
    }
    // The placeholder: a box as wide as a tree, standing on the baseline.
    let side = 2 * TIMES * QUANTA_PER_MU;
    let s = side as f64 / 8192.0;
    items.push(Item::Instance { symbol: ghost, xform: Xform::new([s, 0.0, 0.0, s, x as f64, (baseline - side) as f64])?, paints });
    Ok(height)
}

fn build() -> Result<(DisplayList, GridRect), Error> {
    let limits = PackLimits::default();
    let mut defs = Defs::default();
    let mut symbols = Vec::new();
    for text in SYMBOLS {
        let symbol = Arc::new(read_symbol(text.as_bytes(), &limits)?);
        let r = defs.add_symbol(symbol.clone())?;
        symbols.push((symbol, r));
    }
    let ghost = defs.add_placeholder(Placeholder::new(GridPoint::new(8192, 8192), "world-basic/terrain.volcano", Missing::NotFound)?)?;
    let patterns = patterns(&mut defs)?;
    let width = MARGIN + symbols.iter().map(|(s, _)| TIMES * s.info().default_size + MARGIN).sum::<i64>() + 2 * TIMES * QUANTA_PER_MU + MARGIN;
    let mut items = Vec::new();
    let mut top = 0;
    for palette in [read_palette(PARCHMENT.as_bytes(), &limits)?, read_palette(PRINT.as_bytes(), &limits)?] {
        top += row(top, width, &symbols, &palette, ghost, &patterns, &mut items)?;
    }
    Ok((DisplayList::new(items, defs, ViewId(0), Lod::FULL)?, GridRect::new(GridPoint::new(0, 0), GridPoint::new(width, top))))
}

fn main() -> Result<(), Error> {
    let out = std::env::args().nth(1).ok_or("usage: specimen <out folder>")?;
    let (list, area) = build()?;
    for report in list.placeholders() {
        eprintln!("{}", report.message().english());
    }
    let px = |q: i64| u32::try_from(q * PX_PER_MU / QUANTA_PER_MU).unwrap_or(u32::MAX);
    let target = Target::raster(area, px(area.max().x), px(area.max().y))?;
    let dir = NativeDir::open(out)?;
    let Output::Pixels(pixels) = CpuBackend.render(&list, target, &CancelToken::new(), &NoProgress)? else { return Err("not pixels".into()) };
    let mut png = Vec::new();
    fantasymapcraft_render::write_pixels_png(pixels, &mut Bytes(&mut png))?;
    write_durable(&dir, &Name::new("specimen.png")?, &png)?;
    let Output::Document { bytes, .. } = CpuBackend.render(&list, Target::vector(area, TargetKind::Svg)?, &CancelToken::new(), &NoProgress)? else {
        return Err("not a document".into());
    };
    write_durable(&dir, &Name::new("specimen.svg")?, &bytes)?;
    Ok(())
}

struct Bytes<'a>(&'a mut Vec<u8>);

impl fantasymapcraft_base::io::Sink for Bytes<'_> {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), fantasymapcraft_base::io::IoRefusal> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
    fn sync_data(&mut self) -> Result<(), fantasymapcraft_base::io::IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), fantasymapcraft_base::io::IoRefusal> {
        Ok(())
    }
}
