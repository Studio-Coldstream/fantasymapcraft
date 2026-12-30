//! Labels in the list (R5-TE2): placed at their anchor by their alignment, along a curve within
//! `text`'s bound, flipped upright, halos beneath every label's glyphs, culled with their halo, and
//! everything that cannot be drawn reported. The faces are craft-fonts' stand-ins (OFL-1.1,
//! compiled in from craft-fonts; no font file is in this repository); the pack, look, texts and
//! curves are our own, written for these tests.

use std::sync::{Arc, OnceLock};

use fantasymapcraft_base::{Explain, Limits};
use fantasymapcraft_derive::{
    Budget, Built, CancelToken, Fonts, Item, Lod, NoProgress, Notice, Partition, View, ViewId, Work, build_display_list, labels_list,
};
use fantasymapcraft_doc::{Align, Bookkeeping, CoreKind, Label, LabelAnchor, LabelOverrides, Map, ObjectContent, Payload, PayloadKind, RefId};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::{ItemId, Pack, PackLimits, Sha256};

use super::{extent, new_map};

const Q: f64 = 1024.0;

pub(crate) const MANIFEST: &str = r#"
format = 1
id = "test-names"
version = 1
name = "Label test pack"
licence = "CC0-1.0"
modes = ["world"]
"#;

pub(crate) const PALETTE: &str = r##"
id = "names"
name = "Names"
mode = "world"

[roles]
paper = "#f4ecd8"
ground = "#e6dcc4"
shade = "#f4ecd800"
ink = "#2e261c"
forest = "stipple"

[print]
paper = { grey = 255 }
ground = { grey = 240 }
shade = { grey = 255 }
ink = { grey = 20 }
forest = { grey = 60, pattern = "stipple" }
"##;

pub(crate) const LOOK: &str = r##"
id = "named"
name = "Named"
mode = "world"
theme = "names"
palette = "names"

[styles."world.land"]
fill = "#d8c49a"
"##;

/// The compiled-in bytes of a craft-fonts Latin face.
fn face(family: &str, style: &str) -> &'static [u8] {
    let font = craft_fonts::LATIN_FONTS.iter().find(|f| f.family == family && f.style == style).unwrap();
    craft_fonts::embedded(font).unwrap()
}

fn font_ref(family: &str, style: &str) -> String {
    let sha: Vec<String> = Sha256::of(face(family, style)).0.iter().map(u8::to_string).collect();
    format!("{{ family = \"{family} {style}\", version = \"craft-fonts.26a7923\", sha256 = [{}] }}", sha.join(","))
}

/// The stand-in styles: town names (roman, haloed in paper), water (italic), a chain of two faces
/// neither of which is given, a style whose halo is too close to its text (with and without a
/// halo width), one whose halo is clear (transparent), one with a halo too wide for `text`, the
/// largest size a pack allows, and ones painted with a pattern: its text, its text in the face not
/// given, its halo, and its halo with no width.
pub(crate) fn theme() -> String {
    let roman = font_ref("Source Serif 4", "Regular");
    let italic = font_ref("Source Serif 4", "Italic");
    let chain = format!("{italic}, {}", font_ref("Source Serif 4", "Bold"));
    let style = |id: &str, font: &str, size: f64, fill: &str, halo: &str, width: f64| {
        format!(
            "[texts.\"{id}\"]\nfonts = [{font}]\nsize = {size:?}\ncase = \"preserve\"\nspacing = 0.0\nfill = \"{fill}\"\nhalo = \"{halo}\"\nhalo_width = {width:?}\n\n"
        )
    };
    format!(
        "id = \"names\"\nname = \"Names\"\nmodes = [\"world\"]\n\n{}{}{}{}{}{}{}{}{}{}{}{}{}",
        style("names.small", &roman, 1.5, "ink", "paper", 0.4),
        style("names.town", &roman, 2.0, "ink", "paper", 0.4),
        style("names.water", &italic, 2.0, "ink", "paper", 0.4),
        style("names.chain", &chain, 2.0, "ink", "paper", 0.4),
        style("names.faint", &roman, 2.0, "ground", "paper", 0.4),
        style("names.faint-bare", &roman, 2.0, "ground", "paper", 0.0),
        style("names.clear", &roman, 2.0, "ink", "shade", 0.4),
        style("names.wide", &roman, 2.0, "ink", "paper", 4.0),
        style("names.huge", &roman, 4096.0, "ink", "paper", 0.0),
        style("names.patterned", &roman, 2.0, "forest", "paper", 0.4),
        style("names.patterned-italic", &italic, 2.0, "forest", "paper", 0.4),
        style("names.patterned-halo", &roman, 2.0, "ink", "forest", 0.4),
        style("names.patterned-bare", &roman, 2.0, "ink", "forest", 0.0),
    )
}

fn pack() -> Arc<Pack> {
    static PACK: OnceLock<Arc<Pack>> = OnceLock::new();
    PACK.get_or_init(|| pack_of(&theme())).clone()
}

pub(crate) fn pack_of(theme: &str) -> Arc<Pack> {
    let files: [(&str, &[u8]); 4] = [
        ("pack.toml", MANIFEST.as_bytes()),
        ("palettes/names.toml", PALETTE.as_bytes()),
        ("themes/names.toml", theme.as_bytes()),
        ("looks/named.toml", LOOK.as_bytes()),
    ];
    Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
}

/// The test pack with one symbol more, given as its file.
pub(crate) fn pack_with(symbol: &str) -> Arc<Pack> {
    let theme = theme();
    let files: [(&str, &[u8]); 5] = [
        ("pack.toml", MANIFEST.as_bytes()),
        ("palettes/names.toml", PALETTE.as_bytes()),
        ("themes/names.toml", theme.as_bytes()),
        ("looks/named.toml", LOOK.as_bytes()),
        ("symbols/lined-corner.toml", symbol.as_bytes()),
    ];
    Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
}

/// The roman face only: the italic is left out on purpose.
pub(crate) fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut fonts = Fonts::new();
        fonts.add_static("Source Serif 4 Regular", ItemId::new("craft-fonts.26a7923").unwrap(), face("Source Serif 4", "Regular")).unwrap();
        fonts
    })
}

pub(crate) fn p(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * Q).round() as i64, (y * Q).round() as i64)
}

fn label(text: &str, style: &str, anchor: LabelAnchor, align: Align, overrides: LabelOverrides) -> ObjectContent {
    ObjectContent::new("Name", Payload::Label(Label { text: text.into(), style: RefId::new(style).unwrap(), anchor, align, overrides, leader: None }))
}

pub(crate) fn at(text: &str, x: f64, y: f64, align: Align) -> ObjectContent {
    label(text, "names.town", LabelAnchor::Point(p(x, y)), align, LabelOverrides::default())
}

fn along(text: &str, points: &[GridPoint]) -> ObjectContent {
    label(text, "names.town", LabelAnchor::Curve(points.to_vec()), Align::Centre, LabelOverrides::default())
}

fn map_of(labels: Vec<ObjectContent>) -> Map {
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    for l in labels {
        map = map.with_new_object(CoreKind::WorldNames, None, l, &mut bk).unwrap().0;
    }
    map
}

pub(crate) fn build_with(map: &Map, fonts: &Fonts, region: GridRect) -> Built {
    build_in(pack(), map, fonts, region)
}

pub(crate) fn build_in(pack: Arc<Pack>, map: &Map, fonts: &Fonts, region: GridRect) -> Built {
    let look = pack.look(&ItemId::new("named").unwrap()).unwrap().clone();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let packs = [pack];
    build_display_list(
        View { id: ViewId(1), map, packs: &packs, fonts, workers: &fantasymapcraft_derive::InOrder },
        &look,
        Lod::FULL,
        region,
        &Partition::none(),
        &mut work,
    )
    .unwrap()
}

fn build(map: &Map) -> Built {
    build_with(map, fonts(), extent())
}

/// Every item of the Names layer, in drawing order.
pub(crate) fn names(built: &Built) -> Vec<Item> {
    let mut out = Vec::new();
    let mut stack: Vec<&Item> = built.list.items().iter().rev().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group { items, .. } => stack.extend(items.iter().rev()),
            other => out.push(other.clone()),
        }
    }
    out
}

/// The glyph runs' ink, in drawing order.
pub(crate) fn inks(built: &Built) -> Vec<Arc<MultiPolygon>> {
    names(built).into_iter().filter_map(|i| if let Item::Glyphs { run } = i { Some(Arc::clone(run.ink())) } else { None }).collect()
}

/// The halos, in drawing order.
fn halos(built: &Built) -> Vec<Arc<MultiPolygon>> {
    names(built).into_iter().filter_map(|i| if let Item::Path { geom, .. } = i { Some(geom) } else { None }).collect()
}

fn mu(b: GridRect) -> [f64; 4] {
    [b.min().x as f64 / Q, b.min().y as f64 / Q, b.max().x as f64 / Q, b.max().y as f64 / Q]
}

pub(crate) fn bounds(region: &MultiPolygon) -> [f64; 4] {
    mu(region.bounds().unwrap())
}

#[test]
fn point_and_curve_labels_sit_at_their_anchor_by_their_alignment() {
    let start = bounds(&inks(&build(&map_of(vec![at("Harrowmere", 10.0, 0.0, Align::Start)])))[0]);
    let centre = bounds(&inks(&build(&map_of(vec![at("Harrowmere", 10.0, 0.0, Align::Centre)])))[0]);
    let end = bounds(&inks(&build(&map_of(vec![at("Harrowmere", 10.0, 0.0, Align::End)])))[0]);
    // Start begins at the point, End finishes at it, Centre straddles it; all at the point's height.
    assert!(start[0] >= 9.9 && start[0] < 10.5, "start {start:?}");
    assert!(end[2] <= 10.1 && end[2] > 9.5, "end {end:?}");
    assert!(centre[0] < 10.0 && centre[2] > 10.0 && ((centre[0] + centre[2]) / 2.0 - 10.0).abs() < 0.2, "centre {centre:?}");
    for b in [start, centre, end] {
        assert!(b[1] < 0.0 && b[3] > -0.5, "the text sits on the point's height: {b:?}");
    }
    // An offset raises a point label (y is down).
    let raised = label("Harrowmere", "names.town", LabelAnchor::Point(p(10.0, 0.0)), Align::Centre, LabelOverrides { offset_mu: 3.0, ..Default::default() });
    let raised = bounds(&inks(&build(&map_of(vec![raised])))[0]);
    assert!((raised[1] - (centre[1] - 3.0)).abs() < 0.01 && (raised[0] - centre[0]).abs() < 0.01, "{raised:?} against {centre:?}");

    // Along a gentle arch: centred on it, the middle of the label over its middle.
    let arch = [p(0.0, 10.0), p(15.0, 4.0), p(30.0, 10.0)];
    let curved = bounds(&inks(&build(&map_of(vec![along("Silverrun", &arch)])))[0]);
    assert!(((curved[0] + curved[2]) / 2.0 - 15.0).abs() < 0.5, "centred along the curve: {curved:?}");
    assert!(curved[1] > 4.0 && curved[3] < 10.0, "on the arch, above its ends: {curved:?}");
}

/// The distance from `q` to the polyline through `points`, in map units.
fn to_curve(q: GridPoint, points: &[GridPoint]) -> f64 {
    let f = |g: GridPoint| [g.x as f64 / Q, g.y as f64 / Q];
    let q = f(q);
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (f(w[0]), f(w[1]));
            let d = [b[0] - a[0], b[1] - a[1]];
            let t = (((q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
            let (x, y) = (a[0] + t * d[0] - q[0], a[1] + t * d[1] - q[1]);
            (x * x + y * y).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// A circular arc of `radius` round `(cx, cy)`, from `from` to `to` radians measured from the
/// top, clockwise on the map; `n` points.
fn arc(cx: f64, cy: f64, radius: f64, from: f64, to: f64, n: usize) -> Vec<GridPoint> {
    (0..=n)
        .map(|i| {
            let t = from + (to - from) * i as f64 / n as f64;
            let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(t / std::f64::consts::TAU);
            p(cx + radius * s, cy - radius * c)
        })
        .collect()
}

#[test]
fn curved_glyphs_stay_within_the_bound_of_their_curve_after_placement() {
    // A wide arc: gentle for a 2-unit size, so nothing is reported and every letter hugs it.
    let curve = arc(30.0, 60.0, 50.0, -0.5, 0.5, 6);
    let built = build(&map_of(vec![along("The Long Water", &curve)]));
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::LabelWarnings { .. })), "{:?}", built.notices);
    let ink = &inks(&built)[0];
    // Each letter sits on the curve: none of its ink further than its height (an em of 2, with
    // the bound) from the stored curve, smoothed or not.
    let far = ink.rings().flat_map(|r| r.points().iter().copied()).map(|q| to_curve(q, &curve)).fold(0.0, f64::max);
    assert!(far < 2.0 + fantasymapcraft_derive::text::BOUND_EM * 2.0, "a glyph strays {far} from its curve");

    // A hairpin: too tight, reported, still drawn.
    let tight = [p(0.0, 0.0), p(3.0, -3.0), p(0.5, -0.2)];
    let built = build(&map_of(vec![along("Narrows", &tight)]));
    assert_eq!(inks(&built).len(), 1);
    assert!(
        built.notices.iter().any(|n| matches!(n, Notice::LabelWarnings { layer: CoreKind::WorldNames, count: 1, .. })),
        "a curve too tight is reported: {:?}",
        built.notices
    );
    // A program is told which by its number, a person by its words alone.
    let warned = built.notices.iter().find(|n| matches!(n, Notice::LabelWarnings { .. })).unwrap();
    let told = fantasymapcraft_base::Explain::message(warned).english();
    assert!(told.contains("\"Narrows\" (") && told.contains("1.8 map units"), "a program has the measure: {told}");
    let tight = fantasymapcraft_derive::text::LayoutWarning::TooTight {
        clusters: 0..3,
        radius: fantasymapcraft_base::Mu(1.25),
        deviation: fantasymapcraft_base::Mu(0.5),
    };
    let told = fantasymapcraft_base::Explain::message(&tight).english();
    assert!(told.contains("1.25") && told.contains("0.5"), "and those of a bend: {told}");
    let Notice::LabelWarnings { labels, .. } = warned else { unreachable!() };
    let read = labels[0].for_a_person().english();
    assert!(read.starts_with("“Narrows” is longer than its curve, by about 2 map units"), "{read}");
}

#[test]
fn a_curve_drawn_right_to_left_flips_to_read_upright() {
    let curve = arc(30.0, 60.0, 50.0, -0.4, 0.4, 5);
    let reversed: Vec<GridPoint> = curve.iter().rev().copied().collect();
    let forward = inks(&build(&map_of(vec![along("Silverrun", &curve)])))[0].clone();
    let built = build(&map_of(vec![along("Silverrun", &reversed)]));
    let backward = &inks(&built)[0];
    let (f, b) = (bounds(&forward), bounds(backward));
    for i in 0..4 {
        assert!((f[i] - b[i]).abs() < 0.05, "the reversed curve's label is the same, upright: {f:?} against {b:?}");
    }
    // Reading upright is the label as it should be: not reported.
    assert!(built.notices.iter().all(|n| !matches!(n, Notice::LabelWarnings { .. } | Notice::LabelsPlainer { .. })), "{:?}", built.notices);
    // A positive offset raises the label above the line as it reads, on the reversed curve too
    // (there, to the right looking along the stored points).
    let raised = LabelOverrides { offset_mu: 3.0, ..Default::default() };
    let up = label("Silverrun", "names.town", LabelAnchor::Curve(reversed), Align::Centre, raised);
    let up = bounds(&inks(&build(&map_of(vec![up])))[0]);
    assert!(up[1] < b[1] - 2.0 && up[3] < b[3] - 2.0, "raised on the screen: {up:?} against {b:?}");
}

/// A curve label that asks to read the other way is the same letters turned half round: below the line it stood on, raised
/// down the screen, whichever way its curve was drawn.
#[test]
fn a_curve_label_flipped_reads_the_other_way() {
    let line = [p(-40.0, 0.0), p(0.0, 0.0), p(40.0, 0.0)];
    let reversed: Vec<GridPoint> = line.iter().rev().copied().collect();
    let one = |curve: &[GridPoint], flip: bool| {
        let overrides = LabelOverrides { offset_mu: 3.0, flip, ..Default::default() };
        let built = build(&map_of(vec![label("Silverrun", "names.town", LabelAnchor::Curve(curve.to_vec()), Align::Centre, overrides)]));
        assert!(built.notices.iter().all(|n| !matches!(n, Notice::LabelsPlainer { .. })), "{:?}", built.notices);
        bounds(&inks(&built)[0])
    };
    let (upright, flipped) = (one(&line, false), one(&line, true));
    assert!(upright[3] < 0.0 && flipped[1] > 0.0, "above its line, and below it: {upright:?} {flipped:?}");
    for i in 0..4 {
        assert!((flipped[i] + upright[(i + 2) % 4]).abs() < 0.05, "turned half round: {upright:?} {flipped:?}");
    }
    assert_eq!(one(&reversed, true), flipped);
}

#[test]
fn every_halo_lies_beneath_every_labels_glyphs() {
    // Two names close enough that each one's halo overlaps the other's letters.
    let built = build(&map_of(vec![at("Ashford", 10.0, 0.0, Align::Centre), at("Bramble", 10.0, 1.6, Align::Centre)]));
    let order: Vec<bool> = names(&built).iter().map(|i| matches!(i, Item::Glyphs { .. })).collect();
    assert_eq!(order, [false, false, true, true], "both halos, then both names' glyphs");
    let (h, g) = (halos(&built), inks(&built));
    assert!(bounds(&h[0])[3] > bounds(&g[1])[1], "the first halo reaches the second name");
    for (halo, ink) in h.iter().zip(&g) {
        let (a, b) = (bounds(halo), bounds(ink));
        assert!(a[0] < b[0] && a[1] < b[1] && a[2] > b[2] && a[3] > b[3], "a halo surrounds its name");
    }
    // One that goes without leaves the other's.
    let bare = LabelOverrides { bare: true, ..Default::default() };
    let one = build(&map_of(vec![
        label("Ashford", "names.town", LabelAnchor::Point(p(0.0, 0.0)), Align::Centre, bare),
        label("Hythe", "names.town", LabelAnchor::Point(p(0.0, 200.0)), Align::Centre, LabelOverrides::default()),
    ]));
    assert_eq!((halos(&one).len(), inks(&one).len()), (1, 2));
    // The stand-in style keeps its text readable on its halo (R4 E7, rule 21) and says nothing.
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::LowContrast { .. })), "{:?}", built.notices);
    // One too close to its halo is drawn and reported; a halo too wide for `text` is narrowed.
    let named = |style: &str, y: f64| label("Mistvale", style, LabelAnchor::Point(p(0.0, y)), Align::Centre, LabelOverrides::default());
    let built = build(&map_of(vec![named("names.faint", 0.0), named("names.wide", 20.0)]));
    assert_eq!(inks(&built).len(), 2);
    let low = |built: &Built| -> Vec<String> {
        built.notices.iter().filter_map(|n| if let Notice::LowContrast { style, .. } = n { Some(style.clone()) } else { None }).collect()
    };
    assert_eq!(low(&built), ["names.faint"]);
    assert!(built.notices.iter().any(|n| matches!(n, Notice::LabelsPlainer { count: 1, .. })), "{:?}", built.notices);
    // A halo that is not drawn (no width) is not judged; a transparent one is judged on the worse
    // ground it lets through, so ink on it is reported though its colour alone is paper.
    let built = build(&map_of(vec![named("names.faint-bare", 0.0), named("names.clear", 20.0)]));
    assert_eq!(low(&built), ["names.clear"]);
}

#[test]
fn a_label_is_kept_where_only_its_halo_reaches() {
    let map = map_of(vec![at("Harrowmere", 10.0, 0.0, Align::Start)]);
    let whole = build(&map);
    let (halo, ink) = (halos(&whole)[0].bounds().unwrap(), inks(&whole)[0].bounds().unwrap());
    // A region left of the letters that only the halo reaches.
    let x = (halo.min().x + ink.min().x) / 2;
    assert!(x < ink.min().x);
    let region = GridRect::new(GridPoint::new(x - 4096, -4096), GridPoint::new(x, 4096));
    assert_eq!(inks(&build_with(&map, fonts(), region)).len(), 1, "kept for its halo");
    // An em (2 map units) clear of the halo: past the label's footprint too.
    let beyond = GridRect::new(GridPoint::new(x - 8192, -4096), GridPoint::new(halo.min().x - 2048, 4096));
    assert!(inks(&build_with(&map, fonts(), beyond)).is_empty(), "culled where nothing of it reaches");
}

#[test]
fn a_style_whose_face_is_missing_draws_nothing_and_is_reported() {
    let water = label("Grey Sound", "names.water", LabelAnchor::Point(p(0.0, 0.0)), Align::Centre, LabelOverrides::default());
    let map = map_of(vec![water, at("Ashford", 10.0, 10.0, Align::Centre)]);
    let built = build(&map);
    assert_eq!(inks(&built).len(), 1, "the town is drawn, the water name is not");
    let missing: Vec<_> = built.notices.iter().filter(|n| matches!(n, Notice::MissingFont { .. })).collect();
    assert!(matches!(missing.as_slice(), [Notice::MissingFont { layer: CoreKind::WorldNames, font, count: 1 }] if font.contains("Italic")), "{missing:?}");
    assert!(missing[0].message().english().contains("Italic"));
    // Every face of a chain that is missing is named in the one notice.
    let chain = label("Grey Sound", "names.chain", LabelAnchor::Point(p(0.0, 0.0)), Align::Centre, LabelOverrides::default());
    let built = build(&map_of(vec![chain]));
    let named: Vec<&str> = built.notices.iter().filter_map(|n| if let Notice::MissingFont { font, .. } = n { Some(font.as_str()) } else { None }).collect();
    assert!(matches!(named.as_slice(), [font] if font.contains("Italic") && font.contains("Bold")), "{named:?}");
    // With no fonts at all, nothing is drawn and both are reported as this host having none.
    let none = build_with(&map, Fonts::none(), extent());
    assert!(inks(&none).is_empty() && halos(&none).is_empty());
    assert!(none.notices.iter().any(|n| matches!(n, Notice::NoFonts { layer: CoreKind::WorldNames, count: 2 })), "{:?}", none.notices);
    assert!(!none.notices.iter().any(|n| matches!(n, Notice::MissingFont { .. })));
}

/// The first plainer reason in `built`'s notices, if any.
fn plainer(built: &Built) -> Option<String> {
    built.notices.iter().find_map(|n| if let Notice::LabelsPlainer { reason, .. } = n { Some(reason.clone()) } else { None })
}

#[test]
fn stored_values_past_what_text_takes_are_held_to_it_and_drawn_plainer() {
    let o = LabelOverrides::default();
    let flat = || LabelAnchor::Curve(vec![p(0.0, 0.0), p(30.0, 0.0)]);
    // Letter spacing: the document allows 4 ems, `text` 2; held to 2, wider than 1.5.
    let spaced = |s: f64| {
        bounds(
            &inks(&build(&map_of(vec![label(
                "Ashford",
                "names.town",
                LabelAnchor::Point(p(0.0, 0.0)),
                Align::Start,
                LabelOverrides { letter_spacing: Some(s), ..o },
            )])))[0],
        )
    };
    let wide =
        build(&map_of(vec![label("Ashford", "names.town", LabelAnchor::Point(p(0.0, 0.0)), Align::Start, LabelOverrides { letter_spacing: Some(3.0), ..o })]));
    assert_eq!(inks(&wide).len(), 1, "drawn");
    assert!(plainer(&wide).is_some_and(|r| r.contains("size apart")), "{:?}", wide.notices);
    let (held, two, less) = (bounds(&inks(&wide)[0]), spaced(2.0), spaced(1.5));
    assert!((held[2] - two[2]).abs() < 1e-9 && held[2] > less[2], "held to 2 ems: {held:?}, {two:?}, {less:?}");
    // A curve offset past 8 ems: held to 8 ems (16 map units at size 2), drawn.
    let off = build(&map_of(vec![label("Ashford", "names.town", flat(), Align::Centre, LabelOverrides { offset_mu: 9000.0, ..o })]));
    assert_eq!(inks(&off).len(), 1, "drawn");
    assert!(plainer(&off).is_some_and(|r| r.contains("off its curve")), "{:?}", off.notices);
    let b = bounds(&inks(&off)[0]);
    assert!(b[3] < -15.0 && b[3] > -17.0, "set off 16 map units above its curve: {b:?}");
    // A size past `text`'s largest: held to it, drawn.
    let big = build(&map_of(vec![label("Big", "names.huge", LabelAnchor::Point(p(0.0, 0.0)), Align::Centre, LabelOverrides { size_scale: Some(16.0), ..o })]));
    assert_eq!(inks(&big).len(), 1, "drawn");
    assert!(plainer(&big).is_some_and(|r| r.contains("size")), "{:?}", big.notices);
    assert!(!big.notices.iter().any(|n| matches!(n, Notice::Undrawable { .. })), "{:?}", big.notices);
}

#[test]
fn hostile_labels_are_refused_or_bounded_and_reported() {
    let o = LabelOverrides::default();
    let point = |y: f64| LabelAnchor::Point(p(0.0, y));
    let zigzag: Vec<GridPoint> = (0..4096).map(|i| p(f64::from(i) * 0.24, if i % 2 == 0 { 0.0 } else { 40.0 })).collect();
    // Each kind alone, so every label is accounted for: drawn, refused or blank.
    let cases: Vec<(&str, ObjectContent, &str)> = vec![
        // The most text a label holds, all wide letters: within `text`'s budget.
        ("the most text", label(&"W".repeat(1024), "names.town", point(0.0), Align::Centre, o), "drawn"),
        ("spaces only", label("   ", "names.town", point(0.0), Align::Centre, o), "blank"),
        ("past the largest size", label("Big", "names.huge", point(0.0), Align::Centre, LabelOverrides { size_scale: Some(16.0), ..o }), "drawn"),
        ("the smallest scale", label("Small", "names.town", point(0.0), Align::Centre, LabelOverrides { size_scale: Some(1.0 / 16.0), ..o }), "drawn"),
        (
            "a curve too long to sample",
            label("Zigzag", "names.town", LabelAnchor::Curve(zigzag), Align::Centre, LabelOverrides { size_scale: Some(1.0 / 16.0), ..o }),
            "refused",
        ),
        ("a style no one has", label("Nowhere", "names.none", point(0.0), Align::Centre, o), "refused"),
    ];
    for (what, case, want) in cases {
        let built = build(&map_of(vec![case]));
        let refused = built.notices.iter().any(|n| matches!(n, Notice::Undrawable { layer: CoreKind::WorldNames, what: PayloadKind::Label, count: 1, .. }));
        let blank = built.notices.iter().any(|n| matches!(n, Notice::BlankLabels { layer: CoreKind::WorldNames, count: 1 }));
        let drawn = inks(&built).len() == 1;
        let got = match (drawn, refused, blank) {
            (true, false, false) => "drawn",
            (false, true, false) => "refused",
            (false, false, true) => "blank",
            other => panic!("{what}: drawn, refused and blank are {other:?}: {:?}", built.notices),
        };
        assert_eq!(got, want, "{what}: {:?}", built.notices);
        // Every label drawn stays inside the map's limits.
        let limits = Limits::default().max_extent_quanta();
        for ink in inks(&built) {
            let b = ink.bounds().unwrap();
            assert!(b.min().x.abs() <= limits && b.max().y.abs() <= limits, "{what}");
        }
    }
}

#[test]
fn a_text_role_painted_with_a_pattern_is_drawn_in_its_print_grey() {
    use fantasymapcraft_pack::{Colour, Role};
    let built = build(&map_of(vec![label("Darkwood", "names.patterned", LabelAnchor::Point(p(0.0, 0.0)), Align::Centre, LabelOverrides::default())]));
    let colours: Vec<Colour> = names(&built).into_iter().filter_map(|i| if let Item::Glyphs { run } = i { Some(run.colour()) } else { None }).collect();
    assert_eq!(colours, [Colour([60, 60, 60, 255])], "{:?}", built.notices);
    assert!(built.notices.contains(&Notice::PatternGrey { role: Role::Forest }), "{:?}", built.notices);
}

#[test]
fn a_patterns_grey_is_reported_only_where_a_label_draws_it() {
    use fantasymapcraft_pack::Role;
    let grey = Notice::PatternGrey { role: Role::Forest };
    let one = |style: &str| build(&map_of(vec![label("Darkwood", style, LabelAnchor::Point(p(0.0, 0.0)), Align::Centre, LabelOverrides::default())]));
    // Its face is not given: not drawn, and said so only.
    let missing = one("names.patterned-italic");
    assert!(inks(&missing).is_empty());
    assert!(missing.notices.iter().any(|n| matches!(n, Notice::MissingFont { .. })), "{:?}", missing.notices);
    assert!(!missing.notices.contains(&grey), "a label not drawn reports its grey: {:?}", missing.notices);
    // A halo with no width is not drawn, so its grey is not said; one that is drawn is.
    let bare = one("names.patterned-bare");
    assert!(inks(&bare).len() == 1 && halos(&bare).is_empty());
    assert!(!bare.notices.contains(&grey), "a halo not drawn reports its grey: {:?}", bare.notices);
    let haloed = one("names.patterned-halo");
    assert_eq!(halos(&haloed).len(), 1);
    assert!(haloed.notices.contains(&grey), "{:?}", haloed.notices);
}

/// #782: names drawn alone (what an editor draws over its map while they move) are the same
/// halos and letters, in the same order, as the map's own list draws for them; a name not asked
/// for is left out, and none asked for draws nothing.
#[test]
fn names_drawn_alone_are_drawn_as_the_map_draws_them() {
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    let mut ids = Vec::new();
    for (text, y) in [("Ashford", 0.0), ("Bramble", 1.6), ("Corriden", 30.0)] {
        let (next, id) = map.with_new_object(CoreKind::WorldNames, None, at(text, 10.0, y, Align::Centre), &mut bk).unwrap();
        (map, ids) = (next, [ids, vec![id]].concat());
    }
    let chosen = [ids[0], ids[2]];
    // The items of the groups the map's list draws for `chosen`, in drawing order.
    let mut of_chosen = Vec::new();
    let built = build(&map);
    let mut stack: Vec<&Item> = built.list.items().iter().rev().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group { object: Some(id), items, .. } if chosen.contains(id) => of_chosen.extend(items.iter().cloned()),
            Item::Group { items, .. } => stack.extend(items.iter().rev()),
            _ => {}
        }
    }
    let look = pack().look(&ItemId::new("named").unwrap()).unwrap().clone();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let packs = [pack()];
    let view = View { id: ViewId(1), map: &map, packs: &packs, fonts: fonts(), workers: &fantasymapcraft_derive::InOrder };
    let (list, covers) = labels_list(view, &look, &chosen, &mut work).unwrap().expect("drawn");
    let mut alone = Vec::new();
    for item in list.items() {
        let Item::Group { object, items, .. } = item else { panic!("a name's group: {item:?}") };
        assert!(object.is_some_and(|id| chosen.contains(&id)), "only the names asked for");
        alone.extend(items.iter().cloned());
    }
    assert_eq!(alone.len(), 4, "two halos and two names' letters");
    assert_eq!(alone, of_chosen, "drawn as the map draws them");
    let inside = |b: GridRect| covers.min().x <= b.min().x && covers.min().y <= b.min().y && covers.max().x >= b.max().x && covers.max().y >= b.max().y;
    for item in &alone {
        let b = match item {
            Item::Path { geom, .. } => geom.bounds(),
            Item::Glyphs { run } => run.ink().bounds(),
            _ => None,
        };
        assert!(b.is_some_and(inside), "what they cover holds every halo and letter");
    }
    let view = View { id: ViewId(1), map: &map, packs: &packs, fonts: fonts(), workers: &fantasymapcraft_derive::InOrder };
    assert!(labels_list(view, &look, &[], &mut work).unwrap().is_none(), "none asked for, none drawn");
}

/// A name's own outline, or the map's for its style, is drawn where the look's style gives a halo a colour and no width; without
/// either there is none.
#[test]
fn an_outline_of_ones_own_is_drawn_where_the_looks_has_no_width() {
    use fantasymapcraft_doc::{LookOverrides, MapLook};
    let at = LabelAnchor::Point(p(32.0, 32.0));
    let bare = |halo| map_of(vec![label("Name", "names.faint-bare", at.clone(), Align::Centre, LabelOverrides { halo, ..LabelOverrides::default() })]);
    assert!(halos(&build(&bare(None))).is_empty());
    assert_eq!(halos(&build(&bare(Some(0.1)))).len(), 1, "the name's own");
    let overrides = LookOverrides::default().with_outline(&RefId::new("names.faint-bare").unwrap(), Some(100), None).unwrap();
    let map = bare(None);
    let map = map.with_look(MapLook { overrides, ..map.look().clone() }, map.packs().to_vec()).unwrap();
    assert_eq!(halos(&build(&map)), halos(&build(&bare(Some(0.1)))), "the map's for its style");
}

/// The look's outline goes with the size of the letters: the same share of smaller ones, and no wider than the look says round larger
/// ones. One of the label's own keeps its share at any size. A colour of its own, or the map's for its style, is the outline's.
#[test]
fn an_outline_goes_with_the_size_of_its_letters_and_has_a_colour_of_its_own() {
    use fantasymapcraft_doc::{LookOverrides, MapLook};
    let named = |overrides| map_of(vec![label("Name", "names.town", LabelAnchor::Point(p(32.0, 32.0)), Align::Centre, overrides)]);
    // How far the outline reaches past the letters.
    let reach = |scale: f64, halo| {
        let built = build(&named(LabelOverrides { size_scale: Some(scale), halo, ..LabelOverrides::default() }));
        let (h, g) = (bounds(&halos(&built)[0]), bounds(&inks(&built)[0]));
        g[0] - h[0]
    };
    let (half, whole, double) = (reach(0.5, None), reach(1.0, None), reach(2.0, None));
    assert!((half * 2.0 - whole).abs() < 0.01 && (double - whole).abs() < 0.01, "{half} {whole} {double}");
    let own = [0.5, 1.0, 2.0].map(|s| reach(s, Some(0.1)));
    assert!((own[0] * 2.0 - own[1]).abs() < 0.01 && (own[1] * 2.0 - own[2]).abs() < 0.01, "{own:?}");

    let painted = |map: &Map| {
        names(&build(map)).into_iter().find_map(|i| if let Item::Path { paint: fantasymapcraft_derive::Paint::Solid(c), .. } = i { Some(c.0) } else { None })
    };
    let (mine, maps) = ([200, 60, 40, 255], [40, 60, 200, 255]);
    let look = |map: Map| {
        let overrides = LookOverrides::default().with_outline(&RefId::new("names.town").unwrap(), None, Some(maps)).unwrap();
        map.with_look(MapLook { overrides, ..map.look().clone() }, map.packs().to_vec()).unwrap()
    };
    let coloured = named(LabelOverrides { halo_colour: Some(mine), ..LabelOverrides::default() });
    assert_eq!(painted(&look(named(LabelOverrides::default()))), Some(maps));
    assert_eq!((painted(&coloured), painted(&look(coloured.clone()))), (Some(mine), Some(mine)));
}

/// A name of water on land has the ground's colour round its letters, that of a biome there too, and another when that changes; at sea it
/// has its style's, the sea's, and one with a colour of its own keeps it wherever it stands (N212).
#[test]
fn a_water_name_on_land_is_ringed_in_the_colour_of_the_ground_there() {
    use crate::biomes::{biome, square};
    let pack = |sea: &str, ground: &str, grass: &str| {
        let palette = PALETTE
            .replace("ground = \"#e6dcc4\"", &format!("ground = \"{ground}\"\nsea = \"{sea}\"\nbiome_grass = \"{grass}\""))
            .replace("[print]", "[print]\nsea = { grey = 200 }\nbiome_grass = { grey = 180 }");
        let roman = font_ref("Source Serif 4", "Regular");
        let water = format!(
            "[texts.\"names.sea\"]\nfonts = [{roman}]\nsize = 2.0\ncase = \"preserve\"\nspacing = 0.0\nfill = \"ink\"\nhalo = \"sea\"\nhalo_width = 0.4\n"
        );
        let theme = theme() + &water;
        let files: [(&str, &[u8]); 4] = [
            ("pack.toml", MANIFEST.as_bytes()),
            ("palettes/names.toml", palette.as_bytes()),
            ("themes/names.toml", theme.as_bytes()),
            ("looks/named.toml", LOOK.as_bytes()),
        ];
        Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
    };
    let named = |x: f64, overrides| label("Name", "names.sea", LabelAnchor::Point(p(x, 32.0)), Align::Centre, overrides);
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    // Land with a meadow on its right side, and the sea past it.
    let land = super::region(&mut bk, square(0.0, 0.0, 64.0));
    for (core, content) in [
        (CoreKind::WorldLand, land),
        (CoreKind::WorldLand, biome(square(34.0, 10.0, 30.0), "biome_grass", 0)),
        (CoreKind::WorldNames, named(16.0, LabelOverrides::default())),
        (CoreKind::WorldNames, named(48.0, LabelOverrides::default())),
        (CoreKind::WorldNames, named(90.0, LabelOverrides::default())),
        (CoreKind::WorldNames, named(16.0, LabelOverrides { halo_colour: Some([200, 60, 40, 255]), ..LabelOverrides::default() })),
    ] {
        map = map.with_new_object(core, None, content, &mut bk).unwrap().0;
    }
    let region = GridRect::new(p(-10.0, -10.0), p(120.0, 80.0));
    // Round the name on bare ground, in the meadow, at sea, and the one of a colour of its own: what is painted last beneath the letters.
    let round = |sea: &str, ground: &str, grass: &str| {
        let built = build_in(pack(sea, ground, grass), &map, fonts(), region);
        let items = names(&built);
        let first = items.iter().position(|i| matches!(i, Item::Glyphs { .. })).unwrap();
        let halos = items[first - 4..first].iter().map(|i| {
            let Item::Path { paint: fantasymapcraft_derive::Paint::Solid(c), .. } = i else { panic!("a halo") };
            [c.0[0], c.0[1], c.0[2]]
        });
        halos.collect::<Vec<_>>()
    };
    let own = [200, 60, 40];
    assert_eq!(round("#2060a0", "#e6dcc4", "#80a050"), [[0xe6, 0xdc, 0xc4], [0x80, 0xa0, 0x50], [0x20, 0x60, 0xa0], own]);
    assert_eq!(round("#104080", "#c0b090", "#608040"), [[0xc0, 0xb0, 0x90], [0x60, 0x80, 0x40], [0x10, 0x40, 0x80], own]);
}
