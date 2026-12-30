//! The PDF writer's counted peak against its estimate (`render::pdf::required_bytes`), on lists
//! that each write many of one thing (#589, #650): the estimate decides whether an export may
//! run, so it must hold for every kind of list, not only for the maps at hand.

use fantasymapcraft_base::{Limits, Quanta};
use fantasymapcraft_derive::{Defs, DisplayList, Item, Lod, Missing, Opacity, Paint, PathStyle, Pattern, Placeholder, RolePaints, ViewId, Xform};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::Colour;

use super::*;

/// Half the side of the square the lists are drawn in, in quanta.
const HALF: i64 = 1 << 22;

/// A fixed pseudo-random sequence (xorshift), so coordinates have the long decimals real ones have.
struct Scatter(u64);

impl Scatter {
    fn next(&mut self, range: std::ops::Range<i64>) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        range.start + i64::try_from(self.0 % u64::try_from(range.end - range.start).unwrap()).unwrap()
    }

    /// A small triangle somewhere in the square.
    fn triangle(&mut self) -> Arc<MultiPolygon> {
        let (x, y) = (self.next(-HALF..HALF - 4096), self.next(-HALF..HALF - 4096));
        region([(x, y), (x + 2111, y + 33), (x + 1007, y + 1999)])
    }
}

fn region(points: impl IntoIterator<Item = (i64, i64)>) -> Arc<MultiPolygon> {
    let ring = Ring::new(points.into_iter().map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    Arc::new(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// A colour of its own for each `i`.
fn colour(i: u32, alpha: u8) -> Colour {
    let [a, b, c, _] = i.to_le_bytes();
    Colour([a, b, c, alpha])
}

fn fill(geom: Arc<MultiPolygon>, paint: Paint) -> Item {
    Item::Path { geom, style: PathStyle::Fill, paint }
}

/// A group at an opacity of its own for each `i`, always below full.
fn faded(i: u32, items: Vec<Item>) -> Item {
    let opacity = Opacity::new(0.25 + f64::from(i) / 100_000.0).unwrap();
    Item::Group { layer: CoreKind::WorldLand, object: None, consequence: false, opacity, clip: None, items }
}

/// A map of names along curves and at points, each with its halo, in the development look.
fn labelled_list() -> DisplayList {
    use fantasymapcraft_doc::{Align, Label, LabelAnchor, LabelOverrides, ObjectContent, Payload, RefId};
    let mut fonts = fantasymapcraft_derive::Fonts::new();
    for family in ["Source Serif 4", "Noto Sans Hebrew", "Noto Sans Arabic", "Noto Sans Devanagari"] {
        let face = craft_fonts::LATIN_FONTS.iter().chain(craft_fonts::FONTS).find(|f| f.family == family && f.style == "Regular").unwrap();
        let version = fantasymapcraft_pack::ItemId::new(format!("sha256.{}", &face.sha256[..32])).unwrap();
        fonts.add_static(&format!("{family} Regular"), version, craft_fonts::embedded(face).unwrap()).unwrap();
    }
    let mut map = session().map().unwrap().clone();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    for i in 0..400i64 {
        let at = GridPoint::new(-900_000 + 90_000 * (i % 20), -900_000 + 90_000 * (i / 20));
        let curve = (0..6).map(|k| GridPoint::new(at.x + 20_000 * k, at.y + if k % 2 == 0 { 0 } else { 6_000 })).collect();
        let label = Label {
            text: "The Long Water of Ashford".into(),
            style: RefId::new("names.default").unwrap(),
            anchor: if i % 2 == 0 { LabelAnchor::Point(at) } else { LabelAnchor::Curve(curve) },
            align: Align::Centre,
            overrides: LabelOverrides::default(),
            leader: None,
        };
        map = map.with_new_object(CoreKind::WorldNames, None, ObjectContent::new("Name", Payload::Label(label)), &mut bk).unwrap().0;
    }
    let session = Session::with_map(map, Some(fantasymapcraft_engine::looks::development(MapKind::World).unwrap()))
        .unwrap()
        .with_fonts(Box::leak(Box::new(fonts)))
        .with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()]);
    let built = crate::built(&session);
    /// How many (glyph runs, paths within the Names layer).
    fn names(items: &[Item], within: bool) -> (usize, usize) {
        items.iter().fold((0, 0), |(runs, paths), item| match item {
            Item::Glyphs { .. } => (runs + 1, paths),
            Item::Path { .. } => (runs, paths + usize::from(within)),
            Item::Group { layer, items, .. } => {
                let (r, p) = names(items, within || *layer == CoreKind::WorldNames);
                (runs + r, paths + p)
            }
            Item::Instance { .. } => (runs, paths),
        })
    }
    let (runs, halos) = names(built.items(), false);
    assert!(runs > 100 && halos >= runs, "every name is drawn over its halo: {runs} runs, {halos} halos");
    built
}

/// The list of `case`, and what it is made of.
fn list(case: &str) -> DisplayList {
    let mut s = Scatter(0x1234_5678);
    let mut defs = Defs::default();
    let items = match case {
        // Points, and little else: one outline, as long as a generated continent's.
        "one long outline" => {
            let n = 260_000;
            let x = |i: i64| -HALF + 2 * HALF * i / n;
            let ring = (0..n).map(|i| (x(i), if i == 0 || i == n - 1 { HALF } else { s.next(-HALF..HALF - 2) }));
            vec![fill(region(ring), Paint::Solid(colour(1, 255)))]
        }
        // Paths, each with its own colour, opacity and pen.
        "many small paths" => (0..45_000u32)
            .map(|i| {
                let style = if i % 2 == 0 { PathStyle::Fill } else { PathStyle::Stroke { width: Quanta(17 + i64::from(i % 999)) } };
                Item::Path { geom: s.triangle(), style, paint: Paint::Solid(colour(i, u8::try_from(i % 250).unwrap() + 1)) }
            })
            .collect(),
        // Thin strokes and fills in patterns that each make a stream of their own.
        "patterned strokes and fills" => (0..9_000u32)
            .map(|i| {
                let mark = region([(0, 0), (128, 0), (128, 256)]);
                let tile = GridPoint::new(256 + i64::from(i), 256);
                let pattern = Pattern::new(tile, (i % 3 == 0).then(|| colour(2, 255)), vec![(mark, colour(i, 255))]).unwrap();
                let paint = Paint::Pattern(defs.add_pattern(Arc::new(pattern)).unwrap());
                let style = if i % 2 == 0 { PathStyle::Fill } else { PathStyle::Stroke { width: Quanta(99) } };
                Item::Path { geom: s.triangle(), style, paint }
            })
            .collect(),
        // Groups inside groups with hardly anything in them: each is a stream of its own.
        "opacity groups" => {
            (0..600u32).map(|k| (0..14).fold(fill(s.triangle(), Paint::Solid(colour(k, 255))), |inner, depth| faded(14 * k + depth, vec![inner]))).collect()
        }
        // One symbol, turned and scaled differently at each use.
        "turned symbols" => {
            let map = instance_map();
            let built = crate::built(&map);
            fn first(items: &[Item]) -> Option<&Item> {
                items.iter().find_map(|i| match i {
                    Item::Instance { .. } => Some(i),
                    Item::Group { items, .. } => first(items),
                    _ => None,
                })
            }
            let Some(Item::Instance { symbol, paints, .. }) = first(built.items()) else { panic!("the map has symbols") };
            defs = built.defs().clone();
            let mut part = |range: i64| s.next(-range..range) as f64;
            (0..45_000)
                .map(|_| {
                    let (a, b) = (part(1 << 20) / 1e6, part(1 << 20) / 1e6);
                    let xform = Xform::new([a, b, -b, a, part(HALF) + 0.37, part(HALF) + 0.11]).unwrap();
                    Item::Instance { symbol: *symbol, xform, paints: paints.clone() }
                })
                .collect()
        }
        // Clips, each around next to nothing, at full opacity (no stream of their own).
        "clipped groups" => (0..45_000u32)
            .map(|i| {
                let items = vec![fill(s.triangle(), Paint::Solid(colour(i, 255)))];
                Item::Group {
                    layer: CoreKind::WorldLand,
                    object: None,
                    consequence: false,
                    opacity: Opacity::OPAQUE,
                    clip: Some(defs.add_clip(s.triangle()).unwrap()),
                    items,
                }
            })
            .collect(),
        // Stand-ins for missing symbols, each its own.
        "placeholders" => {
            let paints = Arc::new(RolePaints::new(fantasymapcraft_pack::Mode::World, [], Quanta(64)).unwrap());
            (0..9_000u32)
                .map(|i| {
                    let (x, y) = (s.next(-HALF..HALF - 8192), s.next(-HALF..HALF - 8192));
                    let stand_in = Placeholder::new(GridPoint::new(4096 + i64::from(i % 999), 4096), format!("missing {i}"), Missing::NotFound).unwrap();
                    Item::Instance {
                        symbol: defs.add_placeholder(stand_in).unwrap(),
                        xform: Xform::new([1.0, 0.0, 0.0, 1.0, x as f64, y as f64]).unwrap(),
                        paints: paints.clone(),
                    }
                })
                .collect()
        }
        "labels with halos" => return labelled_list(),
        other => panic!("no case {other}"),
    };
    DisplayList::new(items, defs, ViewId(1), Lod::FULL).unwrap()
}

/// Whatever a list is made of, the writer allocates no more than the estimate it is admitted on.
#[test]
fn the_pdf_writer_keeps_within_its_estimate_whatever_it_writes() {
    const TEST: &str = "pdf::the_pdf_writer_keeps_within_its_estimate_whatever_it_writes";
    if let Ok(case) = std::env::var(CHILD) {
        let area = GridRect::new(GridPoint::new(-HALF, -HALF), GridPoint::new(HALF, HALF));
        println!("{REPORT} {}", writer_peak(&list(&case), area));
        return;
    }
    for case in [
        "one long outline",
        "many small paths",
        "patterned strokes and fills",
        "opacity groups",
        "turned symbols",
        "clipped groups",
        "placeholders",
        "labels with halos",
    ] {
        let (code, stdout, stderr) = fantasymapcraft_testkit::kill::process::run_test_alone_with(TEST, &[(CHILD, case.to_owned())]).unwrap();
        assert_eq!(code, Some(0), "{case}: the child failed\n{stderr}");
        let report: Value = stdout.lines().find_map(|l| l.split_once(REPORT)).and_then(|(_, r)| serde_json::from_str(r.trim()).ok()).unwrap_or(Value::Null);
        let (estimate, peak) = report["estimate"].as_u64().zip(report["peak"].as_u64()).unwrap_or_else(|| panic!("{case}: no report\n{stdout}"));
        let _ = writeln!(std::io::stderr(), "{case}: estimate {estimate}, peak {peak}: {:.2}", estimate as f64 / peak as f64);
        assert!(peak <= estimate, "{case}: the PDF writer allocated {peak}, past its estimate of {estimate}");
    }
}
