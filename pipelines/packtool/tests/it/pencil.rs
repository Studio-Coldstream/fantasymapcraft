//! The pencil generators and the Pencil theme's anchor sheet (R4 pencil, D141, D142): E1 on every
//! slot; E6 on the anchor seeds; a smudge darkest towards the light and inside its face; every
//! shade a face of its body away from the light; the two looks painting the same marks, Graphite
//! alone with grain and guides; the paper showing through light marks only; a stipple anchored to
//! the paper; a World smudge that may be translucent and is measured over the land.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::blake3;
use fantasymapcraft_derive::{Item, Paint};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_pack::{Geometry, PartKind, Role, Symbol};
use packtool::check::{self, Input, Rules};
use packtool::generators::pencil::scene::Mark;
use packtool::generators::pencil::{Touch, smudge};
use packtool::generators::{self, Candidate, Theme};
use packtool::hand::{Hand, rect};
use packtool::palette::{self, Relation};
use packtool::pencil_sheet::{self, grain, stipple};
use packtool::policy::Repo;
use packtool::rng::Stream;

const THEME: &str = include_str!("../../../themes/pencil/theme.toml");

fn pencil() -> Theme {
    generators::theme(&Repo::here().unwrap(), "pencil").unwrap()
}

/// Shared immutable candidates; the independent regeneration test does not use this cache.
fn defaults() -> &'static [Candidate] {
    static DRAWN: std::sync::OnceLock<Vec<Candidate>> = std::sync::OnceLock::new();
    DRAWN.get_or_init(|| {
        let theme = pencil();
        generators::generate(&theme, None, &theme.default_seeds()).unwrap()
    })
}

fn drawn(theme: &Theme, slot: &str, seeds: impl IntoIterator<Item = u64>) -> Vec<Candidate> {
    let seeds: Vec<Seed> = seeds.into_iter().map(Seed).collect();
    generators::generate(theme, Some(slot), &seeds).unwrap()
}

fn op(a: &MultiPolygon, b: &MultiPolygon, how: BoolOp) -> MultiPolygon {
    boolean(a, b, how, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap()
}

/// Every part of `symbol` in `role` and `kind`, as one region.
fn parts(symbol: &Symbol, role: Role, kind: PartKind) -> MultiPolygon {
    let mut out = MultiPolygon::empty();
    for p in symbol.parts().iter().filter(|p| p.role == role && p.kind == kind) {
        if let Geometry::Fill(r) = &p.geometry {
            out = if out.is_empty() { r.clone() } else { op(&out, r, BoolOp::Union) };
        }
    }
    out
}

/// What stands in the light: its fill in the land's colour or in the paper's.
fn body(symbol: &Symbol) -> MultiPolygon {
    op(&parts(symbol, Role::Ground, PartKind::Fill), &parts(symbol, Role::Paper, PartKind::Fill), BoolOp::Union)
}

fn square(x: i64, y: i64, side: i64) -> MultiPolygon {
    rect(GridPoint::new(x, y), GridPoint::new(x + side, y + side)).unwrap()
}

/// How many of `region`'s polygons have their first point inside `within`.
fn inside(region: &MultiPolygon, within: &MultiPolygon) -> usize {
    region.polygons().iter().filter(|p| packtool::hand::covers(within, p.outer().points()[0])).count()
}

/// The one expected digest of the Pencil theme's candidates, every slot, the theme's seeds (1 to
/// 4, the pack sheet's): BLAKE3 of their files, in order (E1; the gate runs it on every target). A change to what a
/// pencil generator draws bumps its `VERSION` and this digest together; a change to the theme
/// file's symbol numbers changes this digest alone.
/// `pencil.wayside`'s slots have a digest of their own, below, and so do the drawings of D274
/// (`ALTERNATIVES`), low mountains among them. `pencil.vale`'s are held in `vale.rs`.
const EXPECTED: &str = "a8a93e5dcae85d01c87a47bcdeefea7fa0732db20396e53b05970ae99e67e17f";
const EXPECTED_WAYSIDE: &str = "2b6ac980dd3262af72838ec3873bd6d84741a6e3920f4dcdabcb16b76407ded1";
const EXPECTED_ALTERNATIVES: &str = "14760629058751bab575bb21c432b949330a7e095786f96be8cd917b7d6c89e8";
const ALTERNATIVES: [&str; 3] = ["landmark.bridge.timber", "terrain.hill.soft", "terrain.mountain.low"];

#[test]
fn the_pencil_symbols_match_the_one_expected_digest() {
    let theme = pencil();
    let mut bytes = Vec::new();
    let mut waysides = Vec::new();
    let mut alternatives = Vec::new();
    for c in defaults() {
        let of = theme.slots.iter().find(|s| s.id == c.slot).unwrap().generator.id;
        if of == packtool::generators::pencil::vale::ID {
            continue;
        }
        let into = if ALTERNATIVES.contains(&c.slot.as_str()) {
            &mut alternatives
        } else if of == packtool::generators::pencil::wayside::ID {
            &mut waysides
        } else {
            &mut bytes
        };
        into.extend(c.to_bytes().unwrap());
    }
    let digest = |bytes: &[u8]| blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(digest(&bytes), EXPECTED, "the pencil symbols' bytes changed: on another target, or without a new VERSION");
    assert_eq!(digest(&waysides), EXPECTED_WAYSIDE, "the pencil waysides' bytes changed: on another target, or without a new VERSION");
    assert_eq!(digest(&alternatives), EXPECTED_ALTERNATIVES, "the pencil alternatives' bytes changed: on another target, or without a new VERSION");
}

/// E6 on the theme's seeds (the variants the pack sheet shows, which the pack will ship):
/// every relation, overlaps between the floor and the ceiling.
#[test]
fn the_anchor_seeds_keep_every_relation() {
    let inputs: Vec<Input> = defaults().iter().map(|c| Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() }).collect();
    let rules = Rules::default();
    let report = check::check(&inputs, &rules);
    assert!(report.passed(), "{:#?}", report.lines());
    for s in &report.slots {
        let (lo, hi) = s.overlap.unwrap();
        // Strokes alone have no body to overlap: the places they fill are held.
        let lo = s.place.unwrap_or(lo);
        assert!(rules.family_floor <= lo && hi < rules.copy_ceiling, "{}: the overlaps lie between the floor and the ceiling", s.slot);
    }
}

/// The smudge: every band lies inside its face, none is the whole face, and where they all
/// overlap (the darkest tone) lies towards the light, on the face's left.
#[test]
fn a_smudge_lies_in_its_face_darkest_towards_the_light() {
    let hand = Hand::default();
    let touch: Touch =
        toml::from_str("restate = 0.5\noffset = [0.5, 1.0]\nspan = [0.3, 0.6]\novershoot = [1.0, 2.0]\nbands = [3, 4]\nreach = [0.45, 0.7]\npress = 2.0")
            .unwrap();
    for seed in 1..=12 {
        let mut rng = Stream::new("test.smudge", Seed(seed));
        let face = square(0, 0, 20_000);
        let bands = smudge(&hand, &mut rng, &touch, &face).unwrap();
        assert!(bands.len() >= 3, "seed {seed}: {} bands", bands.len());
        let mut darkest = face.clone();
        for band in &bands {
            assert!(op(band, &face, BoolOp::Difference).is_empty(), "seed {seed}: a band reaches past its face");
            assert!(band.twice_area() < face.twice_area(), "seed {seed}: a band is the whole face");
            darkest = op(&darkest, band, BoolOp::Intersection);
        }
        let b = darkest.bounds().unwrap();
        assert!(b.min().x + b.max().x < 20_000, "seed {seed}: the darkest tone is not towards the light ({b:?})");
    }
    // A touch out of its ranges is refused, never drawn: no bands, or a hostile number of them.
    for bands in [[0, 0], [1, u32::MAX]] {
        let hostile = Touch { bands, ..touch.clone() };
        assert!(smudge(&hand, &mut Stream::new("test.smudge", Seed(1)), &hostile, &square(0, 0, 20_000)).is_err(), "bands {bands:?} smudge");
    }
}

/// N53 for the pencil: the smudge of a peak, a hill, a tree and each later place is a face of its body
/// (inside it, to the booleans' rounding) and lies more right of the body's middle than left.
#[test]
fn every_smudge_is_a_face_of_its_body_away_from_the_light() {
    let theme = pencil();
    for (slot, body_role) in [
        ("terrain.mountain", Role::Ground),
        ("terrain.hill", Role::Ground),
        ("tree.broadleaf", Role::Forest),
        ("tree.conifer", Role::Forest),
        ("settlement.walled", Role::Paper),
        ("landmark.port", Role::Ground),
        ("landmark.temple", Role::Paper),
        ("landmark.tower", Role::Paper),
    ] {
        for c in drawn(&theme, slot, 1..=12) {
            let name = format!("{slot} seed {}", c.seed.0);
            let body = parts(&c.symbol, body_role, PartKind::Fill);
            let shade = parts(&c.symbol, Role::Shade, PartKind::Shade);
            assert!(!shade.is_empty(), "{name}: no smudge");
            let past = op(&shade, &body, BoolOp::Difference);
            let b = body.bounds().unwrap();
            let mid = (b.min().x + b.max().x) / 2;
            if slot == "landmark.tower" {
                // Its shadow falls on the mound, which has no fill of its own: right of it, at its foot.
                let low = b.max().y - (b.max().y - b.min().y) / 4;
                let shadow = past.polygons().iter().filter(|p| MultiPolygon::new([(*p).clone()]).twice_area() * 1000 > shade.twice_area());
                let at: Vec<_> = shadow.map(|p| p.outer().bounds()).collect();
                assert!(at.iter().all(|p| p.max().x > mid && p.min().y > low), "{name}: a shadow that does not lie at its right foot: {at:?} of {b:?}");
            } else {
                assert!(past.twice_area() * 1000 <= shade.twice_area(), "{name}: the smudge reaches past its body");
            }
            let half = |right: bool| {
                let (x0, x1) = if right { (mid, b.max().x + 1) } else { (b.min().x - 1, mid) };
                op(&shade, &rect(GridPoint::new(x0, b.min().y - 1), GridPoint::new(x1, b.max().y + 1)).unwrap(), BoolOp::Intersection).twice_area()
            };
            assert!(half(true) > half(false), "{name}: the smudge is not on the side away from the light");
        }
    }
}

/// How wide and tall `symbol`'s body stands.
fn stands(symbol: &Symbol) -> (i64, i64) {
    let b = body(symbol).bounds().unwrap();
    (b.max().x - b.min().x, b.max().y - b.min().y)
}

/// The later places take their size from the approved ones: a walled town spreads wider than a
/// castle, a lone tower is slimmer than a castle and taller than wide, a temple wider than tall, and a
/// port's mark narrower than any town it stands beside.
#[test]
fn the_later_places_sit_among_the_approved_ones_in_size() {
    let theme = pencil();
    let sizes = |slot: &str| -> Vec<(i64, i64)> { drawn(&theme, slot, 1..=12).iter().map(|c| stands(&c.symbol)).collect() };
    let widest = |slot: &str| sizes(slot).iter().map(|s| s.0).max().unwrap();
    let narrowest = |slot: &str| sizes(slot).iter().map(|s| s.0).min().unwrap();
    assert!(narrowest("settlement.walled") > widest("landmark.castle"), "a walled town is no wider than a castle");
    assert!(widest("landmark.port") < narrowest("place.town"), "a port's mark is as wide as a town");
    assert!(widest("landmark.tower") < narrowest("landmark.castle"), "a lone tower is as wide as a castle");
    for (w, h) in sizes("landmark.tower") {
        assert!(h > w, "a lone tower is wider ({w}) than it is tall ({h})");
    }
    for (w, h) in sizes("landmark.temple") {
        assert!(h < w, "a temple is taller ({h}) than it is wide ({w})");
    }
}

/// What tells each later place apart, pressed dark on its body: a walled town's one gate, in its front;
/// a tower's door at its foot with a slit above it; a temple's gaps between its columns, side by
/// side; and a port's anchor, its ring open so the map shows through it.
#[test]
fn each_later_place_shows_its_telling_mark() {
    let theme = pencil();
    let marks = |slot: &str| -> Vec<(u64, MultiPolygon, MultiPolygon)> {
        let of = |c: Candidate| (c.seed.0, body(&c.symbol), parts(&c.symbol, Role::Settlement, PartKind::Accent));
        drawn(&theme, slot, 1..=12).into_iter().map(of).collect()
    };
    let boxes = |m: &MultiPolygon| -> Vec<_> { m.polygons().iter().map(|p| p.outer().bounds()).collect() };
    for slot in ["settlement.walled", "landmark.tower", "landmark.temple"] {
        for (seed, body, dark) in marks(slot) {
            assert!(op(&dark, &body, BoolOp::Difference).twice_area() * 100 <= dark.twice_area(), "{slot} seed {seed}: its dark marks leave its body");
            let (at, b) = (boxes(&dark), body.bounds().unwrap());
            let half = (b.min().y + b.max().y) / 2;
            match slot {
                "settlement.walled" => assert!(at.len() == 1 && at[0].min().y > half, "seed {seed}: not one gate in the front of the wall"),
                "landmark.tower" => {
                    let door = at.iter().max_by_key(|d| d.max().y).unwrap();
                    let above = at.iter().filter(|d| d.max().y < door.min().y).count();
                    assert!(door.min().y > half && above >= 1 && above + 1 == at.len(), "seed {seed}: no door at the foot with a slit above it");
                }
                _ => assert!(
                    at.len() >= 3 && at.iter().all(|d| at.iter().all(|o| d.min().y < o.max().y)),
                    "seed {seed}: a temple shows {} gaps between its columns, or not side by side",
                    at.len()
                ),
            }
        }
    }
    for (seed, body, _) in marks("landmark.port") {
        let b = body.bounds().unwrap();
        let upper = (b.min().y + b.max().y) / 2;
        let open = body.polygons().iter().flat_map(|p| p.holes()).filter(|h| h.bounds().max().y < upper).count();
        assert_eq!(open, 1, "seed {seed}: the anchor's ring is not open");
    }
}

/// D141, D142: the two looks paint the same marks, each in its own palette: every mark both
/// paint shares its geometry. Bodies (crowns, land) are the paper in both, so tone comes only from
/// shading. Graphite shows construction (restated strokes, guides) faintly and the grain; Ink
/// paints construction in its paper (erased) and draws its patterned shade as stipple.
#[test]
fn the_two_looks_paint_the_same_marks_graphite_alone_with_grain_and_construction() {
    let p = palette::load(&Repo::here().unwrap(), "pencil").unwrap();
    let [graphite, ink] = pencil_sheet::looks(&p).unwrap();
    let paper = |look: &pencil_sheet::Look, role: Role| match look.palette.paint(role) {
        Some(fantasymapcraft_pack::Paint::Colour(c)) => *c,
        _ => panic!("{role:?} is not a colour"),
    };
    for look in [&graphite, &ink] {
        for body in [Role::Ground, Role::Forest] {
            assert_eq!(paper(look, body), paper(look, Role::Paper), "{}: {body:?} is a flat fill, not the paper", look.name);
        }
    }
    let marks = vec![
        Mark::new(Role::Forest, PartKind::Fill, square(0, 0, 60_000)),
        Mark::new(Role::Shade, PartKind::Shade, square(4_000, 4_000, 20_000)),
        Mark::new(Role::Ink, PartKind::Ink, square(30_000, 4_000, 20_000)),
        Mark::new(Role::ForestShade, PartKind::Ink, square(4_000, 40_000, 40_000)),
    ];
    let geometries = |look: &pencil_sheet::Look| -> Vec<(MultiPolygon, fantasymapcraft_pack::Colour)> {
        let mut items = Vec::new();
        pencil_sheet::paint(look, &marks, &mut items).unwrap();
        items.into_iter().filter_map(|i| if let Item::Path { geom, paint: Paint::Solid(c), .. } = i { Some(((*geom).clone(), c)) } else { None }).collect()
    };
    let (g, i) = (geometries(&graphite), geometries(&ink));
    for m in [&marks[0], &marks[2], &marks[3]] {
        assert!(g.iter().any(|(r, _)| *r == m.region) && i.iter().any(|(r, _)| *r == m.region), "{:?} is not painted by both looks", m.role);
    }
    let construction = &marks[3].region;
    assert!(g.iter().any(|(r, c)| r == construction && *c != paper(&graphite, Role::Paper)), "Graphite does not show its construction");
    assert!(i.iter().any(|(r, c)| r == construction && *c == paper(&ink, Role::Paper)), "Ink does not erase its construction");
    // Graphite's shade is its translucent graphite; Ink's is dots inside it.
    assert!(g.iter().any(|(r, c)| *r == marks[1].region && c.0[3] < 255), "Graphite's smudge is not translucent");
    assert!(i.iter().any(|(r, _)| *r != marks[1].region && inside(r, &marks[1].region) > 0), "Ink draws no stipple in the smudge");
    // Grain: the paper's colour over a line, in Graphite only.
    assert!(g.iter().any(|(r, c)| *c == paper(&graphite, Role::Paper) && inside(r, &marks[2].region) > 0), "Graphite shows no grain in its line");
    assert!(!i.iter().any(|(r, c)| *c == paper(&ink, Role::Paper) && inside(r, &marks[2].region) > 0), "Ink shows grain");
}

/// E7's one narrow exemption: land and crowns painted alike (outlined crowns) are shown, not held;
/// crowns merely near the land, or any other pair painted alike, are still found.
#[test]
fn only_outlined_crowns_may_share_the_lands_colour() {
    let edit = |from: &str, to: &str| {
        assert!(THEME.contains(from), "{from}");
        THEME.replacen(from, to, 1)
    };
    let p = palette::palettes(THEME.as_bytes()).unwrap();
    assert!(palette::check(&p.colour, None).is_empty());
    assert!(palette::not_held(&p.colour, None).iter().any(|n| n.why == palette::OUTLINED_WHY), "the exemption is not shown");
    let near = edit("forest = { oklab = [0.9522, 0.0001, 0.0111] }", "forest = { oklab = [0.93, 0.0001, 0.0111] }");
    let found = palette::check(&palette::palettes(near.as_bytes()).unwrap().colour, None);
    assert!(found.iter().any(|f| f.relation == Relation::Separation && f.what == "ground / forest"), "crowns near the land pass: {found:?}");
    // Crowns that print otherwise than the land (a grey, or a pattern) are held too.
    for (what, print) in [("a grey", "forest = { grey = 250 }"), ("a pattern", "forest = { grey = 255, pattern = \"stipple\" }")] {
        let printed = edit("forest = { grey = 255 }", print);
        let found = palette::check(&palette::palettes(printed.as_bytes()).unwrap().colour, None);
        assert!(found.iter().any(|f| f.what == "ground / forest"), "crowns printed with {what} of their own pass: {found:?}");
    }
    let sea = edit("sea = { oklab = [0.897, -0.002, -0.004] }", "sea = { oklab = [0.9522, 0.0001, 0.0111] }");
    let found = palette::check(&palette::palettes(sea.as_bytes()).unwrap().colour, None);
    assert!(found.iter().any(|f| f.relation == Relation::Separation && f.what == "ground / sea"), "a sea like the land passes: {found:?}");
}

/// The grain (on the sheet): the paper shows through a graphite line where the tooth is low, more
/// through a light smudge than through an HB line on the same paper, never through a pressed
/// accent, not where a body in front hides a line, and still through a line drawn over a body.
#[test]
fn the_paper_shows_through_light_marks_not_pressed_or_hidden_ones() {
    let side = 40_000;
    let (line, pressed, hidden, over) = (square(0, 0, side), square(0, 60_000, side), square(60_000, 60_000, side), square(60_000, 0, side));
    let marks = vec![
        Mark::new(Role::Ink, PartKind::Ink, line.clone()),
        Mark::new(Role::Ink, PartKind::Accent, pressed.clone()),
        Mark::new(Role::Ink, PartKind::Ink, hidden.clone()),
        Mark::new(Role::Ground, PartKind::Fill, hidden.clone()),
        Mark::new(Role::Ground, PartKind::Fill, over.clone()),
        Mark::new(Role::Ink, PartKind::Ink, over.clone()),
    ];
    let specks = grain(&marks).unwrap();
    let on_line = inside(&specks, &line);
    assert!(on_line > 0, "no grain in an HB line");
    assert!(inside(&specks, &over) > 0, "no grain in a line drawn over a body");
    assert_eq!(inside(&specks, &pressed), 0, "grain in a pressed accent");
    assert_eq!(inside(&specks, &hidden), 0, "grain where a body in front hides the line");
    // A pressed accent right beside a light stroke: no speck of the stroke reaches into it.
    // (The stroke's edge lies off the tooth's lattice, so its last specks straddle it.)
    let stroke = rect(GridPoint::new(0, 0), GridPoint::new(40_100, side)).unwrap();
    let accent = rect(GridPoint::new(40_100, 0), GridPoint::new(40_700, side)).unwrap();
    let beside = grain(&[Mark::new(Role::Shade, PartKind::Shade, stroke.clone()), Mark::new(Role::Settlement, PartKind::Accent, accent.clone())]).unwrap();
    assert!(inside(&beside, &stroke) > 0);
    assert!(op(&beside, &accent, BoolOp::Intersection).is_empty(), "grain reaches into a pressed accent beside a light stroke");
    let light = grain(&[Mark::new(Role::Shade, PartKind::Shade, line.clone())]).unwrap();
    assert!(inside(&light, &line) > on_line, "a light smudge shows no more grain ({}) than an HB line ({on_line}) on the same paper", inside(&light, &line));
}

/// The stipple is anchored to the paper: two overlapping regions put the same dots where they
/// overlap (so overlapping bands do not get denser), and a region twice as large holds about
/// twice the dots.
#[test]
fn the_stipple_is_anchored_to_the_paper() {
    let (a, b) = (square(0, 0, 40_000), square(20_000, 10_000, 40_000));
    let overlap = op(&a, &b, BoolOp::Intersection);
    let (da, db) = (stipple(&a).unwrap(), stipple(&b).unwrap());
    let in_overlap = |d: &MultiPolygon| {
        let mut firsts: Vec<GridPoint> = d.polygons().iter().map(|p| p.outer().points()[0]).filter(|&q| packtool::hand::covers(&overlap, q)).collect();
        firsts.sort_by_key(|q| (q.x, q.y));
        firsts
    };
    assert!(!in_overlap(&da).is_empty());
    assert_eq!(in_overlap(&da), in_overlap(&db), "the two regions' dots differ where they overlap");
    let big = stipple(&rect(GridPoint::new(0, 0), GridPoint::new(80_000, 40_000)).unwrap()).unwrap();
    let ratio = big.polygons().len() as f64 / da.polygons().len() as f64;
    assert!((1.7..2.3).contains(&ratio), "twice the area holds {ratio} times the dots");
}

/// Gap 2: a World palette may give its smudge (`shade`) an alpha, and no other role; a patterned
/// role has no alpha; a smudge is measured as it lies over the land, so one too dark there is
/// found; and the Ink look's patterned shade is listed as not measured.
#[test]
fn a_world_smudge_may_be_translucent_and_is_measured_over_the_land() {
    let edit = |from: &str, to: &str| {
        assert!(THEME.contains(from), "{from}");
        THEME.replacen(from, to, 1)
    };
    let p = palette::palettes(THEME.as_bytes()).unwrap();
    assert!(palette::check(&p.colour, None).is_empty() && palette::check(&p.looks[0], None).is_empty());
    let ink_alpha = edit("ink = { oklab = [0.3676, -0.0002, -0.0090]", "ink = { alpha = 0.5, oklab = [0.3676, -0.0002, -0.0090]");
    assert!(palette::palettes(ink_alpha.as_bytes()).is_err(), "an ink with an alpha reads");
    let both = edit("pattern = \"stipple\" }", "pattern = \"stipple\", alpha = 0.5 }");
    assert!(palette::palettes(both.as_bytes()).is_err(), "a pattern with an alpha reads");
    // A pattern only where it is meant (the shading): on the ink it would skip the label checks.
    let ink_pattern = edit("ink = { oklab = [0.3676, -0.0002, -0.0090]", "ink = { pattern = \"stipple\", oklab = [0.3676, -0.0002, -0.0090]");
    assert!(palette::palettes(ink_pattern.as_bytes()).is_err(), "a patterned ink reads");
    // The smudge's alpha is World's: a City palette's shade is drawn opaque.
    let city = include_str!("../../../themes/market-town/theme.toml");
    let from = "shade = { oklab = [0.3157, 0.0128, 0.0132]";
    assert!(city.contains(from) && palette::palettes(city.as_bytes()).is_ok());
    let city_alpha = city.replacen(from, "shade = { alpha = 0.3, oklab = [0.3157, 0.0128, 0.0132]", 1);
    assert!(palette::palettes(city_alpha.as_bytes()).is_err(), "a City shade with an alpha reads");
    let dark = edit("alpha = 0.3", "alpha = 0.95");
    let p = palette::palettes(dark.as_bytes()).unwrap();
    let found = palette::check(&p.colour, None);
    assert!(found.iter().any(|f| f.relation == Relation::Label && f.what == "ink on shade"), "a dark smudge over the land is not found: {found:?}");
    let shown = palette::not_held(&p.looks[0], None);
    assert!(shown.iter().any(|n| n.measured.contains("shade")), "the Ink look's stipple is not listed as not measured");
}

/// A pencil slot's wrong parameter is refused on reading the theme file.
#[test]
fn a_pencil_theme_file_is_refused_at_once_for_a_wrong_parameter() {
    assert!(generators::from_file(THEME.as_bytes()).is_ok());
    let broken = [
        ("too many smudge bands", THEME.replacen("bands = [4, 6]", "bands = [4, 9]", 1)),
        ("light from the upper right", THEME.replacen("light = [-1.0, -1.0]", "light = [1.0, -1.0]", 1)),
        ("a hill that could pass its box", THEME.replacen("width = [8000.0, 12000.0]", "width = [8000.0, 16000.0]", 1)),
        ("a rose that could pass its box", THEME.replacen("long = [0.29, 0.36]", "long = [0.29, 0.4]", 1)),
        ("a crown that could pass its box", THEME.replacen("radius = [0.28, 0.34]", "radius = [0.28, 0.4]", 1)),
        ("a walled town that could pass its box", THEME.replacen("spread = [0.28, 0.33]", "spread = [0.28, 0.45]", 1)),
        ("an anchor that could pass its box", THEME.replacen("height = [0.54, 0.6]", "height = [0.54, 0.75]", 1)),
        ("an unknown rank", THEME.replacen("rank = \"town\"", "rank = \"metropolis\"", 1)),
    ];
    for (what, text) in broken {
        assert_ne!(text, THEME, "{what}: the fixture changed nothing");
        assert!(generators::from_file(text.as_bytes()).is_err(), "a theme file with {what} reads");
    }
}

/// The public drawing functions check parameters anyone can build, refusing (never panicking on) a
/// conifer of no tiers, a crown of no lobes or a hill of no width.
#[test]
fn the_public_drawing_functions_refuse_hostile_parameters() {
    use packtool::generators::pencil::{terrain, tree};
    let theme = pencil();
    let params = |slot: &str, key: &str, value: toml::Value| -> toml::Value {
        let mut t = theme.slot(slot).unwrap().params().unwrap();
        t.insert(key.into(), value);
        toml::Value::Table(t)
    };
    let zero = || toml::Value::Array(vec![toml::Value::Integer(0), toml::Value::Integer(0)]);
    let conifer: tree::Conifer = params("tree.conifer", "tiers", zero()).try_into().unwrap();
    assert!(tree::conifer(&conifer, Seed(1)).is_err(), "a conifer of no tiers draws");
    let broadleaf: tree::Broadleaf = params("tree.broadleaf", "lobes", zero()).try_into().unwrap();
    assert!(tree::broadleaf(&broadleaf, Seed(1)).is_err(), "a crown of no lobes draws");
    let flat = toml::Value::Array(vec![toml::Value::Float(0.0), toml::Value::Float(0.0)]);
    let hill: terrain::Hill = params("terrain.hill", "width", flat).try_into().unwrap();
    assert!(terrain::hill_symbol(&hill, Seed(1)).is_err(), "a hill of no width draws");
}

/// Where a river joins a lake the water runs on unbroken (owner, N89): no shore line and no shore
/// shadow lies across the river's mouth, in either look (both paint the same marks).
#[test]
fn no_shore_line_crosses_a_river_mouth() {
    use packtool::generators::pencil::scene::river_and_lake;
    let theme = pencil();
    let params = theme.slot("terrain.hill").unwrap().params().unwrap();
    let hand: Hand = params["hand"].clone().try_into().unwrap();
    let touch: Touch = params["touch"].clone().try_into().unwrap();
    let lake: Vec<[f64; 2]> = (0..24)
        .map(|i| {
            let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(0.5 + f64::from(i) / 24.0);
            [80_000.0 + 40_000.0 * c, 40_000.0 + 30_000.0 * s]
        })
        .collect();
    let mouth = lake[0];
    for seed in 1..=4 {
        let marks = river_and_lake(&hand, &mut Stream::new("test.mouth", Seed(seed)), &touch, [[2_000.0, 6_000.0], mouth], &lake, 5_000.0, &[]).unwrap();
        // Points across the mouth, between its banks, just inside and outside the shore.
        let across: Vec<GridPoint> = [-1_200.0, 0.0, 1_200.0]
            .iter()
            .flat_map(|&dy| [-300.0, 0.0, 300.0].map(|dx| GridPoint::new((mouth[0] + dx) as i64, (mouth[1] + dy) as i64)))
            .collect();
        for m in marks.iter().filter(|m| m.kind != PartKind::Fill) {
            let hit: Vec<&GridPoint> = across.iter().filter(|&&q| packtool::hand::covers(&m.region, q)).collect();
            assert!(hit.is_empty(), "seed {seed}: a {:?} {:?} mark lies across the river's mouth at {mouth:?}: {hit:?}", m.role, m.kind);
        }
    }
    assert!(river_and_lake(&hand, &mut Stream::new("test.mouth", Seed(1)), &touch, [[0.0, 0.0], mouth], &lake, 0.0, &[]).is_err(), "a river of no width draws");
}

/// A straight river `width` wide running along `along` and ending at `end`, as a region.
fn straight_river(end: [f64; 2], along: [f64; 2], width: f64) -> MultiPolygon {
    let l = (along[0] * along[0] + along[1] * along[1]).sqrt();
    let (d, n) = ([along[0] / l, along[1] / l], [-along[1] / l * width / 2.0, along[0] / l * width / 2.0]);
    let back = [end[0] - d[0] * 40_000.0, end[1] - d[1] * 40_000.0];
    let pts = [[back[0] + n[0], back[1] + n[1]], [end[0] + n[0], end[1] + n[1]], [end[0] - n[0], end[1] - n[1]], [back[0] - n[0], back[1] - n[1]]];
    packtool::hand::region(&[pts.map(|p| GridPoint::new(p[0].round() as i64, p[1].round() as i64))]).unwrap()
}

/// A river's mouth on a thin lake (Codex verify, P2): its water stops at the near shore, so the
/// lake's far shore, a little further on, is not reached and no river water pokes past it.
#[test]
fn a_mouth_on_a_thin_lake_leaves_its_far_shore() {
    use packtool::generators::pencil::scene::mouth;
    let lake = rect(GridPoint::new(-20_000, 0), GridPoint::new(20_000, 3_000)).unwrap();
    let water = mouth(&straight_river([0.0, 0.0], [0.0, 1.0], 5_000.0), [0.0, 0.0], [0.0, 1.0], 5_000.0, &lake).unwrap().expect("the river meets the lake");
    for x in [-2_000, 0, 2_000] {
        assert!(packtool::hand::covers(&water, GridPoint::new(x, 0)), "the river's water does not reach the near shore at {x}");
        assert!(!packtool::hand::covers(&water, GridPoint::new(x, 3_100)), "the river's water pokes past the far shore at {x}");
    }
}

/// A river meeting a shore at a shallow angle (10°, Codex verify, P2): its water fills the wedge
/// between its end and the shore, reaching the shore across its whole width, and no further along
/// the shore than its banks.
#[test]
fn a_mouth_at_a_shallow_angle_reaches_the_shore_with_both_banks() {
    use packtool::generators::pencil::scene::mouth;
    let sea = rect(GridPoint::new(-60_000, 0), GridPoint::new(60_000, 40_000)).unwrap();
    let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(10.0 / 360.0);
    let water = mouth(&straight_river([0.0, 0.0], [c, s], 5_000.0), [0.0, 0.0], [c, s], 5_000.0, &sea).unwrap().expect("the river meets the sea");
    assert!(packtool::hand::covers(&water, GridPoint::new(7_000, -150)), "paper shows in the wedge between the river and the shore");
    for x in [1_000, 7_000, 13_000] {
        assert!(packtool::hand::covers(&water, GridPoint::new(x, -10)), "the river's water does not reach the shore at {x}");
    }
    assert!(
        !packtool::hand::covers(&water, GridPoint::new(-20_000, -10)) && !packtool::hand::covers(&water, GridPoint::new(30_000, -10)),
        "the river's water runs along the shore beyond its banks"
    );
}

/// Both looks join a pack (E8, D145): the Graphite palette by `palette.srgb` from the theme's
/// palette snapshot, the Ink palette the same way from a snapshot of its own; each is the palette
/// `check palette` measures, and the pack builds and checks from those records.
#[test]
fn both_looks_palettes_join_a_pack_each_from_its_own_snapshot() {
    use packtool::ledger::Registry;
    use packtool::receipt::Identity;
    let f = crate::records::fresh("pencil-looks");
    std::fs::remove_file(f.pack_file("palettes/parchment.toml")).unwrap();
    let themes = f.path("pipelines/themes/pencil");
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(themes.join("theme.toml"), THEME).unwrap();
    packtool::accept::palettes(&f.repo, &Registry::builtin(), &f.pack, "pencil", 7, &crate::records::approval("coordinator")).unwrap();
    f.authored("pack.toml", "coordinator").unwrap();
    f.build().unwrap();
    let checked = f.check();
    assert!(checked.passed(), "{}", checked.lines().join("\n"));
    let measured = palette::load(&f.repo, "pencil").unwrap();
    let approvals = f.approvals();
    let mut snapshots = Vec::new();
    for (file, made) in [("palettes/pencil-graphite.toml", &measured.colour), ("palettes/pencil-ink.toml", &measured.looks[0])] {
        assert_eq!(std::fs::read(f.pack_file(file)).unwrap(), toml::to_string(made).unwrap().into_bytes(), "{file} is not what check palette measured");
        let Identity::Derived { transform, inputs, .. } = &approvals.newest(file).unwrap().identity else { panic!("{file} is not derived") };
        assert_eq!(transform.as_str(), "palette.srgb");
        snapshots.push(inputs[0].pipeline.clone().expect("a palette's input is its snapshot"));
    }
    assert_ne!(snapshots[0], snapshots[1], "the two looks share one snapshot");
}

/// The lake's shore line after a river meets it, through the public drawing: the `Ink` marks.
fn shore_marks(lake: &[[f64; 2]], source: [f64; 2], end: [f64; 2], width: f64, seed: u64) -> (MultiPolygon, MultiPolygon) {
    use packtool::generators::pencil::scene::river_and_lake;
    let theme = pencil();
    let params = theme.slot("terrain.hill").unwrap().params().unwrap();
    let hand: Hand = params["hand"].clone().try_into().unwrap();
    let touch: Touch = params["touch"].clone().try_into().unwrap();
    let marks = river_and_lake(&hand, &mut Stream::new("test.mouth", Seed(seed)), &touch, [source, end], lake, width, &[]).unwrap();
    let pick = |role: Role, kind: PartKind| {
        marks
            .iter()
            .filter(|m| m.role == role && m.kind == kind)
            .fold(MultiPolygon::empty(), |a, m| if a.is_empty() { m.region.clone() } else { op(&a, &m.region, BoolOp::Union) })
    };
    (pick(Role::Ink, PartKind::Ink), pick(Role::Sea, PartKind::Fill))
}

/// A river into a lake's corner whose sides carry extra points near it (Codex verify, P2): only
/// the shore at the corner opens (at most a few widths along a side the river meets at a slant),
/// however the shore is cut into points; the rest of the lake keeps its line.
#[test]
fn a_mouth_at_a_subdivided_corner_opens_only_the_corner() {
    let mut lake = vec![[0.0, 0.0]];
    lake.extend([1_000.0, 2_000.0, 3_000.0].map(|x| [x, 0.0]));
    lake.extend([[200_000.0, 0.0], [200_000.0, 200_000.0], [0.0, 200_000.0]]);
    lake.extend([3_000.0, 2_000.0, 1_000.0].map(|y| [0.0, y]));
    for seed in 1..=3 {
        let (ink, _) = shore_marks(&lake, [-30_000.0, -30_000.0], [0.0, 0.0], 5_000.0, seed);
        for (x, y) in [(100_000, 0), (200_000, 100_000), (100_000, 200_000), (0, 100_000), (40_000, 0), (0, 40_000)] {
            assert!(packtool::hand::covers(&ink, GridPoint::new(x, y)), "seed {seed}: the shore at ({x}, {y}) is opened");
        }
    }
}

/// A river that ends inside a thin lake (Codex verify, P2): the shore it crosses opens, and the
/// far shore, which it does not reach, keeps its line, with no river water beyond it. (Narrow
/// enough that, however its last stretch leans, its end stays short of the far shore.)
#[test]
fn a_river_ending_inside_a_thin_lake_leaves_the_far_shore() {
    let lake = [[-40_000.0, 0.0], [40_000.0, 0.0], [40_000.0, 3_000.0], [-40_000.0, 3_000.0]];
    for seed in 1..=3 {
        let (ink, water) = shore_marks(&lake, [0.0, -40_000.0], [0.0, 2_000.0], 1_000.0, seed);
        for x in [-1_000, 0, 1_000] {
            assert!(packtool::hand::covers(&ink, GridPoint::new(x, 3_000)), "seed {seed}: the far shore at {x} is opened");
            assert!(!packtool::hand::covers(&water, GridPoint::new(x, 3_300)), "seed {seed}: river water beyond the far shore at {x}");
        }
    }
}

/// A river short of a lake that wraps round to its side (Codex verify pencil4 and pencil5, P2):
/// the land between its end and the near shore joins its water, but not the land round the lake's
/// end beside it, nor the land beyond the far shore, though that land is one piece with the gap,
/// however narrow the way round (pencil5: a lane one unit wide, then a gap of ten beyond the lake).
#[test]
fn a_mouth_keeps_only_the_land_before_the_water_not_round_it() {
    use packtool::generators::pencil::scene::mouth;
    let cases: [(GridPoint, &[(i64, i64)]); 2] = [
        (GridPoint::new(1_000, 3_000), &[(-2_000, 3_500), (0, 6_000), (800, 3_500), (2_000, 2_000), (2_000, 500), (2_000, 6_000)]),
        (GridPoint::new(2_499, 14_990), &[(-2_000, 14_995), (0, 14_995), (2_000, 14_995)]),
    ];
    for (far, beyond) in cases {
        let lake = rect(GridPoint::new(-20_000, 1_000), far).unwrap();
        let water = mouth(&straight_river([0.0, 0.0], [0.0, 1.0], 5_000.0), [0.0, 0.0], [0.0, 1.0], 5_000.0, &lake).unwrap().expect("the river meets the lake");
        for x in [-2_000, 0, 800] {
            assert!(packtool::hand::covers(&water, GridPoint::new(x, 500)), "lake to {far:?}: paper between the river's end and the shore at {x}");
        }
        for &(x, y) in beyond {
            assert!(!packtool::hand::covers(&water, GridPoint::new(x, y)), "lake to {far:?}: the river's water reaches round or past the lake at ({x}, {y})");
        }
    }
}

/// Twice the area of `m`, by its rings' shoelace sums.
fn area(m: &MultiPolygon) -> f64 {
    m.rings()
        .map(|r| {
            let p = r.points();
            (0..p.len()).map(|i| (p[i].x as f64) * (p[(i + 1) % p.len()].y as f64) - (p[(i + 1) % p.len()].x as f64) * (p[i].y as f64)).sum::<f64>()
        })
        .sum::<f64>()
        .abs()
}

/// A river that meets no water (Codex verify pencil4, P2) keeps its banks as drawn, each landing
/// softly at the river's end on its taper, not carried on and cut off square there: within a pen's
/// reach of the end there is less than a third of the ink of an equal stretch further back.
#[test]
fn a_river_meeting_no_water_keeps_its_tapered_banks() {
    let far = [[100_000.0, 100_000.0], [120_000.0, 100_000.0], [120_000.0, 120_000.0], [100_000.0, 120_000.0]];
    let theme = pencil();
    let weight: Hand = theme.slot("terrain.hill").unwrap().params().unwrap()["hand"].clone().try_into().unwrap();
    let r = (2_500.0 + weight.weight) as i64;
    for seed in 1..=4 {
        let (ink, _) = shore_marks(&far, [0.0, -40_000.0], [0.0, 0.0], 5_000.0, seed);
        let near = area(&op(&ink, &rect(GridPoint::new(-r, -r), GridPoint::new(r, r)).unwrap(), BoolOp::Intersection));
        let back = area(&op(&ink, &rect(GridPoint::new(-r, -r - 6_000), GridPoint::new(r, r - 6_000)).unwrap(), BoolOp::Intersection));
        assert!(near * 3.0 < back, "seed {seed}: the banks are cut off square at the river's end ({near} against {back} further back)");
    }
}
