//! Labels drawn (R5-TE2): glyph runs and their halos, laid out by the real list builder, on the
//! CPU and in SVG as outlines. The faces are craft-fonts' stand-ins (OFL-1.1, compiled in from
//! craft-fonts; no font file is in this repository); the pack, look, names and curves are our own,
//! written for these tests and the labels golden (`golden/labels.rs`).

use std::sync::{Arc, OnceLock};

use fantasymapcraft_base::Limits;
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
use fantasymapcraft_derive::pack::{ItemId, Pack, PackLimits, Sha256};
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, DisplayList, Fonts, Item, Lod, NoProgress, Output, Partition, Target, TargetKind, View, ViewId, Work, build_display_list,
};
use fantasymapcraft_doc::{
    Align, Bookkeeping, CoreKind, Label, LabelAnchor, LabelOverrides, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload, RefId,
};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring, Winding};
use fantasymapcraft_render::CpuBackend;

const MANIFEST: &str = r#"
format = 1
id = "test-names"
version = 1
name = "Label test pack"
licence = "CC0-1.0"
modes = ["world"]
"#;

const PALETTE: &str = r##"
id = "names"
name = "Names"
mode = "world"

[roles]
paper = "#f4ecd8"
ink = "#2e261c"
water_ink = "#24404a"

[print]
paper = { grey = 255 }
ink = { grey = 20 }
water_ink = { grey = 40 }
"##;

/// The development look's paper, land and water colours with a theme of names.
const LOOK: &str = r##"
id = "named"
name = "Named"
mode = "world"
theme = "names"
palette = "names"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"
ink = "#3b2f22"
water_line = { distance = 1.5, width = 0.15 }

[styles."world.water"]
fill = "#9fb8b0"
ink = "#3d6470"
"##;

fn face(family: &str, style: &str) -> &'static [u8] {
    let font = craft_fonts::LATIN_FONTS.iter().find(|f| f.family == family && f.style == style).unwrap();
    craft_fonts::embedded(font).unwrap()
}

const VERSION: &str = "craft-fonts.26a7923";

/// A text style `id` in the stand-in face `style` of Source Serif 4, `size` map units, its text in
/// `fill`, haloed in paper `halo` map units wide.
fn text_style(id: &str, style: &str, size: f64, case: &str, fill: &str, halo: f64) -> String {
    let sha: Vec<String> = Sha256::of(face("Source Serif 4", style)).0.iter().map(u8::to_string).collect();
    format!(
        "[texts.\"{id}\"]\nfonts = [{{ family = \"Source Serif 4 {style}\", version = \"{VERSION}\", sha256 = [{}] }}]\nsize = {size:?}\ncase = \"{case}\"\nspacing = {:?}\nfill = \"{fill}\"\nhalo = \"paper\"\nhalo_width = {halo:?}\n\n",
        sha.join(","),
        if case == "upper" { size * 0.3 } else { 0.0 },
    )
}

/// The stand-in styles: realms (spaced capitals), towns (roman) and water (italic, its own ink).
pub fn pack() -> Arc<Pack> {
    static PACK: OnceLock<Arc<Pack>> = OnceLock::new();
    PACK.get_or_init(|| {
        let theme = format!(
            "id = \"names\"\nname = \"Names\"\nmodes = [\"world\"]\n\n{}{}{}",
            text_style("names.realm", "Regular", 4.0, "upper", "ink", 0.5),
            text_style("names.town", "Regular", 2.0, "preserve", "ink", 0.4),
            text_style("names.water", "Italic", 2.4, "preserve", "water_ink", 0.4),
        );
        let files: [(&str, &[u8]); 4] = [
            ("pack.toml", MANIFEST.as_bytes()),
            ("palettes/names.toml", PALETTE.as_bytes()),
            ("themes/names.toml", theme.as_bytes()),
            ("looks/named.toml", LOOK.as_bytes()),
        ];
        Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
    })
    .clone()
}

/// Source Serif 4, roman and italic.
pub fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut fonts = Fonts::new();
        for style in ["Regular", "Italic"] {
            fonts.add_static(&format!("Source Serif 4 {style}"), ItemId::new(VERSION).unwrap(), face("Source Serif 4", style)).unwrap();
        }
        fonts
    })
}

pub fn p(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * 1024.0).round() as i64, (y * 1024.0).round() as i64)
}

/// A land region with this outline (map units), painted as one polygon fill.
fn land(bk: &mut Bookkeeping, points: &[(f64, f64)]) -> ObjectContent {
    let body = MultiPolygon::new([Polygon::new(Ring::new(points.iter().map(|&(x, y)| p(x, y)), &Limits::default()).unwrap(), [])]);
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
    let fill = PolygonEntry {
        id: entry,
        brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
        seed: fantasymapcraft_base::Seed(9),
        mode: Mode::Add,
        body,
        tips: None,
    };
    ObjectContent::new(
        "Land",
        Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline } },
    )
}

pub fn label(text: &str, style: &str, anchor: LabelAnchor, align: Align, overrides: LabelOverrides) -> ObjectContent {
    ObjectContent::new("Name", Payload::Label(Label { text: text.into(), style: RefId::new(style).unwrap(), anchor, align, overrides, leader: None }))
}

/// An island of 64 map units with a realm's name across it, a river's name along a curve, a town's
/// at a point, and a name on a curve drawn right to left (flipped to read upright).
pub fn named_map(with_land: bool) -> Map {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: fantasymapcraft_base::MapId::from_bytes([6; 16]),
        kind: MapKind::World,
        title: "Names".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(64 << 10, 64 << 10)),
        seed: fantasymapcraft_base::Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let mut map = Map::new(meta, &mut bk).unwrap();
    if with_land {
        let island = [(6.0, 8.0), (40.0, 5.0), (58.0, 20.0), (55.0, 50.0), (30.0, 58.0), (8.0, 44.0)];
        map = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, &island), &mut bk).unwrap().0;
    }
    let o = LabelOverrides::default();
    let river = vec![p(14.0, 34.0), p(24.0, 40.0), p(36.0, 36.0), p(48.0, 42.0)];
    let hills = vec![p(48.0, 14.0), p(38.0, 10.0), p(26.0, 12.0)];
    for name in [
        label("Aldermark", "names.realm", LabelAnchor::Point(p(30.0, 24.0)), Align::Centre, o),
        label("Silverrun", "names.water", LabelAnchor::Curve(river), Align::Centre, LabelOverrides { offset_mu: 0.6, ..o }),
        label("Harrowmere", "names.town", LabelAnchor::Point(p(20.0, 48.0)), Align::Start, o),
        label("Greyfells", "names.town", LabelAnchor::Curve(hills), Align::Centre, o),
    ] {
        map = map.with_new_object(CoreKind::WorldNames, None, name, &mut bk).unwrap().0;
    }
    map
}

/// The list of `map` over `area`, in the named look with the stand-in faces.
pub fn named_list(map: &Map, area: GridRect) -> DisplayList {
    let pack = pack();
    let look = pack.look(&ItemId::new("named").unwrap()).unwrap().clone();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let packs = [pack];
    let built = build_display_list(
        View { id: ViewId(1), map, packs: &packs, fonts: fonts(), workers: &fantasymapcraft_derive::InOrder },
        &look,
        Lod::FULL,
        area,
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    built.list
}

pub fn svg(dl: &DisplayList, area: GridRect) -> String {
    match CpuBackend.render(dl, Target::vector(area, TargetKind::Svg).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Document { bytes, .. } => String::from_utf8(bytes).unwrap(),
        other => panic!("not a document: {other:?}"),
    }
}

/// Every filled `<path>` of an SVG document read back: its rings
/// rebuilt into the region they came from, and its fill colour.
fn paths(doc: &str) -> Vec<(MultiPolygon, [u8; 4])> {
    let mut out = Vec::new();
    for element in doc.split("<path ").skip(1) {
        let element = &element[..element.find("/>").unwrap()];
        let d = &element[element.find("d=\"").unwrap() + 3..];
        let d = &d[..d.find('"').unwrap()];
        let fill = &element[element.find("fill=\"#").unwrap() + 7..];
        let rgb: Vec<u8> = (0..3).map(|i| u8::from_str_radix(&fill[2 * i..2 * i + 2], 16).unwrap()).collect();
        let mut polygons: Vec<(Ring, Vec<Ring>)> = Vec::new();
        for points in super::svg::points(d) {
            let ring = Ring::new(points, &Limits::default()).unwrap();
            // A region's rings come outer first, then its holes (wound the other way).
            match ring.winding() {
                Winding::CounterClockwise => polygons.push((ring, Vec::new())),
                Winding::Clockwise => polygons.last_mut().unwrap().1.push(ring),
            }
        }
        out.push((MultiPolygon::new(polygons.into_iter().map(|(o, h)| Polygon::new(o, h))), [rgb[0], rgb[1], rgb[2], 255]));
    }
    out
}

/// E5.3: glyphs and halos read back from SVG reproduce PNG pixels exactly; PDF paths
/// match those SVG outlines within 0.002 pt (serialization and f32 conversion tolerance).
#[test]
fn a_label_draws_alike_in_png_svg_and_pdf() {
    exports_agree(&named_map(false));
}

fn exports_agree(map: &Map) {
    let area = map.meta().extent;
    let dl = named_list(map, area);
    let doc = svg(&dl, area);
    assert!(!doc.contains("<text") && !doc.contains("<font") && !doc.contains("@font-face"), "outlines only");
    // The list's glyph runs and halos, in drawing order, against the SVG's paths.
    let mut drawn = Vec::new();
    let mut stack: Vec<&Item> = dl.items().iter().rev().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group { items, .. } => stack.extend(items.iter().rev()),
            Item::Glyphs { run } => drawn.push(((**run.ink()).clone(), run.colour().0)),
            Item::Path { geom, paint: fantasymapcraft_derive::Paint::Solid(c), .. } => drawn.push(((**geom).clone(), c.0)),
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(drawn.iter().filter(|(_, c)| *c == [0x2e, 0x26, 0x1c, 0xff]).count(), 3, "three names in ink");
    let read = paths(&doc);
    assert_eq!(read, drawn, "the SVG's outlines are the list's glyphs and halos");
    super::pdf::outlines_match(&dl, area, &read.iter().map(|(g, _)| g.clone()).collect::<Vec<_>>());
    // Drawn back on the CPU, the SVG's outlines give the PNG's pixels.
    let back: Vec<Item> = read.into_iter().map(|(region, rgba)| super::fill(Arc::new(region), fantasymapcraft_derive::pack::Colour(rgba))).collect();
    let back = super::list(vec![super::group(CoreKind::WorldNames, 1.0, None, back)], Default::default());
    let (w, h) = (512, 512);
    assert_eq!(super::render_in(&back, area, w, h).rgba(), super::render_in(&dl, area, w, h).rgba(), "PNG and SVG draw alike");
}

#[test]
fn turned_names_keep_the_same_outlines_in_png_svg_and_pdf() {
    let mut map = named_map(false);
    let area = map.meta().extent;
    let old = super::render_in(&named_list(&map, area), area, 512, 512);
    let points: Vec<_> =
        map.objects().iter().filter(|o| matches!(o.payload(), Payload::Label(Label { anchor: LabelAnchor::Point(_), .. }))).map(|o| o.id()).collect();
    let mut bk = Bookkeeping::default();
    for id in points {
        let mut content = map.object(id).unwrap().content().clone();
        let Payload::Label(label) = &mut content.payload else { panic!() };
        label.overrides.rotation = (fantasymapcraft_doc::object::ROTATION_STEPS / 12) as u16;
        map = map.with_object(id, content, &mut bk).unwrap();
    }
    let turned = super::render_in(&named_list(&map, area), area, 512, 512);
    assert_ne!(turned.rgba(), old.rgba(), "non-quarter turns change the picture");
    exports_agree(&map);
}
