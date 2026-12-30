//! The prop generators (R4 B1): Stone and Timber's props, drawn from the committed theme file
//! (`pipelines/themes/stone-and-timber/theme.toml`). E1 on every slot; E6 on the anchor sheet's
//! seeds; one light: every cast shadow falls away from it, on the floor and never over a body,
//! whatever direction the hand states, and every shade is a face of its body away from it (N53);
//! props that break their own pattern now and then (N56); a theme file refused at once for a
//! wrong parameter; a Battle sheet that stands props on the floor under the grid.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::blake3;
use fantasymapcraft_derive::{Item, Paint};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, boolean};
use fantasymapcraft_pack::{Geometry, PartKind, Role, Symbol};
use packtool::check::{self, Input, Rules};
use packtool::generators::{self, Candidate, Theme};
use packtool::policy::Repo;
use packtool::sheet::{self, Entry};

pub(crate) const THEME: &str = include_str!("../../../themes/stone-and-timber/theme.toml");

/// The barrel slot's numbers as the theme file gives them, for its refusal probes.
const BARREL: &str = "radius = [0.22, 0.38]\nheight = [0.4, 1.1]\nlying = 0.3\nlength = [2.2, 2.8]\nlid = 0.4\ncask = [0.28, 0.42]\nsecond = 0.3";

/// The roles a prop's pieces are filled in (`wall_cap`: B2's canvas and rope).
const BODIES: [Role; 5] = [Role::Wood, Role::Stone, Role::Metal, Role::Accent, Role::WallCap];

pub(crate) fn stone_and_timber() -> Theme {
    generators::theme(&Repo::here().unwrap(), "stone-and-timber").unwrap()
}

pub(crate) fn drawn(theme: &Theme, slot: Option<&str>, seeds: impl IntoIterator<Item = u64>) -> Vec<Candidate> {
    let seeds: Vec<Seed> = seeds.into_iter().map(Seed).collect();
    generators::generate(theme, slot, &seeds).unwrap()
}

pub(crate) fn region(symbol: &Symbol, role: Role, kind: PartKind) -> MultiPolygon {
    symbol
        .parts()
        .iter()
        .find(|p| p.role == role && p.kind == kind)
        .map(|p| match &p.geometry {
            Geometry::Fill(r) => r.clone(),
            Geometry::Line(_) => MultiPolygon::empty(),
        })
        .unwrap_or_else(MultiPolygon::empty)
}

pub(crate) fn op(a: &MultiPolygon, b: &MultiPolygon, how: BoolOp) -> MultiPolygon {
    boolean(a, b, how, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap()
}

/// Every piece of a prop: the union of its fills.
fn bodies(symbol: &Symbol) -> MultiPolygon {
    BODIES.iter().fold(MultiPolygon::empty(), |all, &role| {
        let r = region(symbol, role, PartKind::Fill);
        if all.is_empty() {
            r
        } else if r.is_empty() {
            all
        } else {
            op(&all, &r, BoolOp::Union)
        }
    })
}

/// Where `region`'s area lies on average along `dir` (its points weighted by nothing but the
/// rings': enough for which side of a body a region lies on).
fn along(region: &MultiPolygon, dir: [f64; 2]) -> f64 {
    let points: Vec<_> = region.rings().flat_map(|r| r.points().iter().copied()).collect();
    points.iter().map(|p| p.x as f64 * dir[0] + p.y as f64 * dir[1]).sum::<f64>() / points.len().max(1) as f64
}

/// B1's slots: the first fourteen props, those of the anchor sheet (R4 B2's are in `battle.rs`).
pub(crate) const B1: [&str; 14] = [
    "prop.barrel",
    "prop.crate",
    "prop.chest",
    "prop.table",
    "prop.chair",
    "prop.bench",
    "prop.bed",
    "prop.bookshelf",
    "prop.rubble",
    "prop.boulder",
    "prop.pillar",
    "prop.altar",
    "prop.well",
    "prop.brazier",
];

/// The one expected digest of Stone and Timber's B1 props, every slot, the theme's seeds (1 to 4):
/// BLAKE3 of their files, in order. Byte identity across targets is the property itself (R4 plan
/// §1, E1); the gate runs this on Linux, under Wine and on the boxes. A change to what a prop
/// generator draws bumps `prop::VERSION` and this digest together; a change to the theme file's
/// symbol numbers changes this digest alone.
const EXPECTED: &str = "5cba6cb8a17d3b1878b82bb6a4623fbf8a810151b9289f384d68d3dce1247214";

#[test]
fn the_stone_and_timber_props_match_the_one_expected_digest() {
    let theme = stone_and_timber();
    let mut bytes = Vec::new();
    for slot in B1 {
        for c in drawn(&theme, Some(slot), 1..=4) {
            bytes.extend(c.to_bytes().unwrap());
        }
    }
    let digest: String = blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPECTED, "Stone and Timber's prop bytes changed: on another target, or without a new VERSION");
}

/// E6 on the variants the pack ships (B1's anchor sheet and B2's sheet, every slot at seeds 1 to
/// 4; a table set's pieces, R7 B5, at their own seeds): they differ pairwise and are one family, within budget, not cut by their boxes and over
/// their footprints, under W1's thresholds.
#[test]
fn the_anchor_sheets_props_keep_every_relation() {
    let theme = stone_and_timber();
    let inputs: Vec<Input> = generators::generate_default(&theme, None)
        .unwrap()
        .iter()
        .map(|c| Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() })
        .collect();
    let report = check::check(&inputs, &Rules::default());
    assert!(report.passed(), "{:#?}", report.lines());
    assert_eq!(report.slots.len(), theme.slots.len(), "every slot is compared");
}

/// One light: each prop's cast shadow lies on the floor (it covers no piece of the prop), beyond
/// the prop on the side away from the light the hand states; with the light moved to the upper
/// right, the shadows move with it.
#[test]
fn every_cast_shadow_falls_away_from_the_light() {
    let moved = THEME.replacen("light = [-1.0, -1.0]", "light = [1.0, -1.0]", 1);
    assert_ne!(moved, THEME);
    for (theme, away) in [(stone_and_timber(), [1.0, 1.0]), (generators::from_file(moved.as_bytes()).unwrap(), [-1.0, 1.0])] {
        // The props (openings cast no shadow: the wall's preset shades past them).
        for c in drawn(&theme, None, 1..=6).into_iter().filter(|c| c.slot.starts_with("prop.")) {
            let name = format!("{} seed {} (light towards {:?})", c.slot, c.seed.0, [-away[0], -away[1]]);
            let (shadow, body) = (region(&c.symbol, Role::Shadow, PartKind::Shade), bodies(&c.symbol));
            assert!(!shadow.is_empty(), "{name}: no shadow");
            // Over it by nothing more than the integer booleans' rounding to the grid (a thousandth
            // of the shadow); a shadow drawn under the prop would cover a share of each piece.
            let over = op(&shadow, &body, BoolOp::Intersection).twice_area();
            assert!(over * 1000 <= shadow.twice_area(), "{name}: the shadow lies over the prop ({over} of {})", shadow.twice_area());
            assert!(along(&shadow, away) > along(&body, away), "{name}: the shadow does not fall away from the light");
        }
    }
}

/// N53: a rounded piece's shade is a face of the prop (inside its pieces, never a moved copy
/// reaching past them), and on a prop of one piece its side away from the light, whatever
/// direction the hand states.
#[test]
fn every_shade_is_a_face_of_its_body_away_from_the_light() {
    let moved = THEME.replacen("light = [-1.0, -1.0]", "light = [-1.0, 1.0]", 1);
    let (mut shaded, mut sided) = (0, 0);
    for (theme, away) in [(stone_and_timber(), [1.0, 1.0]), (generators::from_file(moved.as_bytes()).unwrap(), [1.0, -1.0])] {
        for slot in ["prop.barrel", "prop.boulder", "prop.pillar", "prop.brazier", "prop.rubble"] {
            for c in drawn(&theme, Some(slot), 1..=10) {
                let name = format!("{} seed {}", c.slot, c.seed.0);
                let (shade, body) = (region(&c.symbol, Role::Ink, PartKind::Shade), bodies(&c.symbol));
                if shade.is_empty() {
                    continue;
                }
                shaded += 1;
                // Past it by nothing more than the booleans' rounding, as for the ink hand's faces.
                let past = op(&shade, &body, BoolOp::Difference).twice_area();
                assert!(past * 1000 <= shade.twice_area(), "{name}: the shade reaches past the prop ({past} of {})", shade.twice_area());
                // The side: on a prop of one piece, its far side (where pieces join, as stones on a
                // heap, the shade of one may lie on the near side of their union).
                if slot != "prop.rubble" && body.polygons().len() == 1 && region(&c.symbol, Role::Stone, PartKind::Fill).polygons().len() <= 1 {
                    sided += 1;
                    assert!(along(&shade, away) > along(&body, away), "{name}: the shade is not on the side away from the light");
                }
            }
        }
    }
    assert!(shaded >= 24 && sided >= 12, "only {shaded} rounded props were shaded, {sided} of one piece");
}

/// Whether a variant breaks its slot's pattern.
type Breaks<'a> = dyn Fn(&Candidate) -> bool + 'a;

/// Whether a prop shows `role` as `kind`.
fn shows(c: &Candidate, role: Role, kind: PartKind) -> bool {
    !region(&c.symbol, role, kind).is_empty()
}

/// N56: now and then a prop breaks its slot's pattern: some barrels stand with their lids off
/// (their dark inside shows) and some do not, some crates and chests stand open, some braziers
/// stand on a stone foot, and some pillars stand broken or with stones at their feet (more stone
/// pieces).
#[test]
fn now_and_then_a_prop_breaks_its_pattern() {
    let theme = stone_and_timber();
    let stones = |c: &Candidate| region(&c.symbol, Role::Stone, PartKind::Fill).polygons().len();
    let cases: [(&str, &Breaks<'_>); 5] = [
        ("prop.barrel", &|c| shows(c, Role::Wall, PartKind::Accent)),
        ("prop.crate", &|c| shows(c, Role::Wall, PartKind::Accent)),
        ("prop.chest", &|c| shows(c, Role::Wall, PartKind::Accent)),
        ("prop.brazier", &|c| shows(c, Role::Stone, PartKind::Fill)),
        ("prop.pillar", &|c| stones(c) > 1),
    ];
    for (slot, breaks) in cases {
        let found: Vec<bool> = drawn(&theme, Some(slot), 1..=24).iter().map(breaks).collect();
        assert!(found.contains(&true), "{slot}: no variant breaks the pattern");
        assert!(found.contains(&false), "{slot}: every variant breaks the pattern");
    }
}

/// A theme file that names a prop parameter wrongly is refused when it is read, before any seed
/// draws: among them numbers that could put a piece or its shadow past the box (it would be cut
/// flat there). The committed one reads.
#[test]
fn a_theme_file_is_refused_at_once_for_a_wrong_prop_parameter() {
    assert!(generators::from_file(THEME.as_bytes()).is_ok());
    let first = "[symbols.slot.params]\n";
    let broken = [
        ("an unknown key", THEME.replacen(first, &format!("{first}wobbly = 1.0\n"), 1)),
        ("a range out of order", THEME.replacen("radius = [0.22, 0.38]", "radius = [0.38, 0.22]", 1)),
        ("a barrel that could reach past its box", THEME.replacen("radius = [0.22, 0.38]", "radius = [0.22, 0.7]", 1)),
        (
            "a box too small for its prop",
            THEME.replacen("placed = { name = \"barrel\", size = [12288, 12288] }", "placed = { name = \"barrel\", size = [8192, 8192] }", 1),
        ),
        ("a shadow that could fall past the box", THEME.replacen("height = [0.4, 1.1]", "height = [0.4, 4.0]", 1)),
        ("a box not a whole number of cells", THEME.replacen("size = [12288, 12288] }", "size = [12000, 12000] }", 1)),
        ("two slots naming their props alike", THEME.replacen("name = \"crate\"", "name = \"barrel\"", 1)),
        ("a hand seen other than from above", THEME.replacen("view = \"top_down\"", "view = \"oblique\"", 1)),
        // Probes the first check let through, each cut at its box (P2-1 of B1's review): a lying
        // barrel whose end corners and taller body reach past the box, and a low barrel whose
        // casks' shadows do.
        (
            "a lying barrel whose ends could pass the box",
            THEME.replacen(
                BARREL,
                "radius = [0.7, 0.7]\nheight = [0.1, 0.1]\nlying = 1.0\nlength = [3.5, 3.5]\nlid = 0.4\ncask = [0.15, 0.15]\nsecond = 0.3",
                1,
            ),
        ),
        (
            "casks whose shadows could pass the box",
            THEME.replacen(BARREL, "radius = [0.6, 0.6]\nheight = [0.1, 0.1]\nlying = 0.0\nlength = [2.2, 2.8]\nlid = 0.0\ncask = [0.6, 0.6]\nsecond = 1.0", 1),
        ),
    ];
    for (what, text) in broken {
        assert_ne!(text, THEME, "{what}: the fixture changed nothing");
        assert!(generators::from_file(text.as_bytes()).is_err(), "a theme file with {what} reads");
    }
}

/// A Battle look has no paper or land: its sheet stands the props on its `floor`, its bands on
/// flagstones and timber by turns, cut into the `surround`, and each band's props are drawn over
/// its quiet `grid`. Stone props only, so `planks` on the sheet is the timber band's.
#[test]
fn a_battle_sheet_stands_props_on_the_floor_under_the_grid() {
    let theme = stone_and_timber();
    let entries: Vec<Entry> = ["prop.rubble", "prop.boulder", "prop.altar"]
        .into_iter()
        .flat_map(|slot| drawn(&theme, Some(slot), 1..=2))
        .map(|c| Entry { source: format!("{}/{}", c.slot, c.file_name()), symbol: c.symbol })
        .collect();
    let palette = theme.palette.as_ref().unwrap();
    let paint = |role: Role| match palette.paint(role) {
        Some(fantasymapcraft_pack::Paint::Colour(c)) => *c,
        _ => panic!("{role:?} is not a colour"),
    };
    let painted = sheet::build_painted(&entries, Some(palette)).unwrap();
    let colours: Vec<fantasymapcraft_pack::Colour> =
        painted.list.items().iter().filter_map(|i| if let Item::Path { paint: Paint::Solid(c), .. } = i { Some(*c) } else { None }).collect();
    assert_eq!(colours.first(), Some(&paint(Role::Floor)), "the cells do not stand on the floor");
    // Each band: the surround, then its floor, flagstones and timber by turns.
    let floors: Vec<_> = colours.windows(2).filter(|w| w[0] == paint(Role::Surround)).map(|w| w[1]).collect();
    assert_eq!(floors, [paint(Role::Floor), paint(Role::Planks), paint(Role::Floor)], "the bands' floors are not flagstone, timber, flagstone");
    // The grid lies under the props: the last band's stone props come after its last grid line.
    let last = |c| colours.iter().rposition(|&x| x == c).unwrap();
    assert!(last(paint(Role::Stone)) > last(paint(Role::Grid)), "the grid is drawn over the props");
}

/// "Not cut by its box" holds a prop's bottom too: a symbol seen from above has no base standing
/// on the box's bottom, and its shadows fall towards it. A barrel with a stroke down to its box's
/// bottom edge is found.
#[test]
fn a_prop_cut_at_its_bottom_is_found() {
    use fantasymapcraft_geom::{GridPoint, Polygon, Ring, Winding};
    use fantasymapcraft_pack::SymbolPart;
    let theme = stone_and_timber();
    let mut set: Vec<Input> = drawn(&theme, Some("prop.barrel"), 1..=4)
        .iter()
        .map(|c| Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() })
        .collect();
    let barrel = drawn(&theme, Some("prop.barrel"), [5]).remove(0);
    let (a, size) = (barrel.symbol.anchor(), barrel.symbol.size());
    let stroke = [GridPoint::new(a.x - 64, a.y), GridPoint::new(a.x + 64, a.y), GridPoint::new(a.x + 64, size.y), GridPoint::new(a.x - 64, size.y)];
    let stroke =
        MultiPolygon::new([Polygon::new(Ring::new(stroke, &fantasymapcraft_base::Limits::default()).unwrap().with_winding(Winding::CounterClockwise), [])]);
    let mut parts = barrel.symbol.parts().to_vec();
    parts.push(SymbolPart { role: Role::Ink, kind: PartKind::Ink, geometry: Geometry::Fill(op(&stroke, &stroke, BoolOp::Union)) });
    let s = &barrel.symbol;
    let (lo, hi) = (GridPoint::new(0, 0), size);
    let foot = Polygon::new(
        Ring::new([lo, GridPoint::new(lo.x, hi.y), hi, GridPoint::new(hi.x, lo.y)], &fantasymapcraft_base::Limits::default())
            .unwrap()
            .with_winding(Winding::CounterClockwise),
        [],
    );
    let cut = Symbol::new(s.info().clone(), size, a, foot, parts).unwrap();
    let c = Candidate { slot: barrel.slot.clone(), generator: "fixture", version: 1, seed: Seed(0), symbol: cut };
    set.push(Input { source: "prop.barrel/cut.toml".into(), bytes: c.to_bytes().unwrap() });
    let report = check::check(&set, &Rules::default());
    assert!(report.fails(check::Relation::NotCut, "prop.barrel/cut.toml"), "{:#?}", report.lines());
}

/// One light over pieces of different heights: a taller piece's shadow falls on the lower pieces
/// it crosses (a bed's pillows under its headboard), painted over them, as well as on the floor.
#[test]
fn a_taller_pieces_shadow_falls_on_the_lower_ones() {
    let theme = stone_and_timber();
    for c in drawn(&theme, Some("prop.bed"), 1..=6) {
        let name = format!("{} seed {}", c.slot, c.seed.0);
        let (on, body) = (region(&c.symbol, Role::Shadow, PartKind::Accent), bodies(&c.symbol));
        assert!(!on.is_empty(), "{name}: the headboard throws no shadow on the bed");
        let past = op(&on, &body, BoolOp::Difference).twice_area();
        assert!(past * 1000 <= on.twice_area(), "{name}: the shadow on the bed lies off it");
    }
}

/// No two pieces of one kind overlap (chairs round a table, a well's posts and its bucket, a
/// column and its fallen drum): `draw` refuses such a prop, so every seed drawing at all is the
/// relation. Over the ship's seeds and well beyond them.
#[test]
fn no_two_pieces_of_one_kind_overlap() {
    let theme = stone_and_timber();
    for slot in ["prop.table", "prop.well", "prop.pillar", "prop.barrel"] {
        let seeds: Vec<Seed> = (1..=72).map(Seed).collect();
        if let Err(e) = generators::generate(&theme, Some(slot), &seeds) {
            panic!("{slot}: {e}");
        }
    }
}

/// D125, the owner's comment on cells 50 and 51: a long table's chairs sit on its two long sides
/// in facing pairs (as many each side), none at its ends, each out of true by no more than the
/// stated bounds (along the table and back from it a little, turned a little); and over the
/// seeds four chairs is the most common count, never above six.
#[test]
fn a_long_tables_chairs_sit_in_facing_pairs() {
    use packtool::generators::prop::wood::{self, Seating};
    let theme = stone_and_timber();
    let params = theme.slot("prop.table").unwrap().params().unwrap();
    let p: wood::Table = toml::Value::Table(params).try_into().unwrap();
    // A point in the table's own frame: along its length (x) and across it (y).
    let local = |s: &Seating, at: [f64; 2]| {
        let (d, a) = ([at[0] - s.centre[0], at[1] - s.centre[1]], -s.turn * std::f64::consts::TAU);
        [d[0] * a.cos() - d[1] * a.sin(), d[0] * a.sin() + d[1] * a.cos()]
    };
    let mut counts = [0usize; 8];
    let mut long = 0;
    for seed in 1..=200 {
        let s = wood::seating(&p, Seed(seed));
        if s.round {
            continue;
        }
        long += 1;
        let n = s.chairs.len();
        assert!((2..=6).contains(&n), "seed {seed}: {n} chairs");
        counts[n] += 1;
        let sides: Vec<f64> = s.chairs.iter().map(|c| local(&s, c.at)[1].signum()).collect();
        assert_eq!(sides.iter().filter(|&&y| y < 0.0).count(), n / 2, "seed {seed}: the chairs are not as many on each long side");
        for c in &s.chairs {
            let (at, nominal) = (local(&s, c.at), local(&s, c.nominal));
            assert!(at[0].abs() < s.length / 2.0, "seed {seed}: a chair at the table's end");
            assert!(at[1].abs() > s.width / 2.0 && nominal[1].abs() > s.width / 2.0, "seed {seed}: a chair off its long side");
            // Out of true by at most 0.08 of its side along the table and 0.1 back from it.
            assert!((at[0] - nominal[0]).abs() <= 0.08 * c.side + 1e-6, "seed {seed}: a chair moved too far along the table");
            let back = at[1].abs() - nominal[1].abs();
            assert!((-1e-6..=0.1 * c.side + 1e-6).contains(&back), "seed {seed}: a chair moved too far from the table");
            let skew = (c.turn - s.turn - 0.25).abs();
            assert!(skew <= 0.04 + 1e-9, "seed {seed}: a chair turned too far");
        }
        // Each chair has its partner facing it across the table.
        for c in &s.chairs {
            let x = local(&s, c.nominal)[0];
            let y = local(&s, c.nominal)[1];
            assert!(
                s.chairs.iter().any(|o| (local(&s, o.nominal)[0] - x).abs() < 1e-6 && local(&s, o.nominal)[1].signum() != y.signum()),
                "seed {seed}: a chair without its partner"
            );
        }
    }
    let most = (0..counts.len()).max_by_key(|&n| counts[n]).unwrap();
    assert!(long >= 100, "only {long} long tables in 200 seeds");
    assert_eq!(most, 4, "the most common count is {most} chairs, not four: {counts:?}");
}
