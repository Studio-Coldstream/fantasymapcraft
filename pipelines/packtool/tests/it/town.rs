//! The town generators (R4 C1): Market Town's town town pieces, drawn from the committed theme
//! file (`pipelines/themes/market-town/theme.toml`). E1 on every slot; E6 on the anchor sheet's
//! seeds; one light: what is in shade (a roof's faces, every cast shadow) lies away from it,
//! whatever direction the hand states (N53); pieces that break their own pattern now and then
//! (N56); a theme file refused at once for a wrong parameter, and a box its check accepts never
//! cutting a piece; a City sheet standing pieces on the ground and its bands on the street.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::blake3;
use fantasymapcraft_derive::{Item, Paint};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, boolean};
use fantasymapcraft_pack::{Geometry, PartKind, Role, Symbol};
use packtool::check::{self, Input, Rules};
use packtool::generators::{self, Candidate, Theme};
use packtool::policy::Repo;
use packtool::sheet::{self, Entry};

const THEME: &str = include_str!("../../../themes/market-town/theme.toml");

/// The theme's roof style preset, as the file gives it.
const ROOF: &str = "[symbols.roof]\nslate = 0.3\nhipped = 0.6\nhip = [0.5, 1.0]\npitch = 0.9\neaves = 0.5\nridge = 0.7\n";

/// The roles a town piece is filled in, but the water it stands by.
const BODIES: [Role; 7] = [Role::Street, Role::Green, Role::Quay, Role::Landmark, Role::RoofTile, Role::RoofSlate, Role::Ink];

fn market_town() -> Theme {
    generators::theme(&Repo::here().unwrap(), "market-town").unwrap()
}

fn drawn(theme: &Theme, slot: Option<&str>, seeds: impl IntoIterator<Item = u64>) -> Vec<Candidate> {
    let seeds: Vec<Seed> = seeds.into_iter().map(Seed).collect();
    generators::generate(theme, slot, &seeds).unwrap()
}

fn region(symbol: &Symbol, role: Role, kind: PartKind) -> MultiPolygon {
    symbol
        .parts()
        .iter()
        .filter(|p| p.role == role && p.kind == kind)
        .filter_map(|p| match &p.geometry {
            Geometry::Fill(r) => Some(r.clone()),
            Geometry::Line(_) => None,
        })
        .fold(MultiPolygon::empty(), |a, r| union(&a, &r))
}

fn op(a: &MultiPolygon, b: &MultiPolygon, how: BoolOp) -> MultiPolygon {
    boolean(a, b, how, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap()
}

fn union(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    if a.is_empty() {
        b.clone()
    } else if b.is_empty() {
        a.clone()
    } else {
        op(a, b, BoolOp::Union)
    }
}

/// Every piece of a town symbol but its water: the union of their fills.
fn bodies(symbol: &Symbol) -> MultiPolygon {
    BODIES.iter().fold(MultiPolygon::empty(), |all, &role| union(&all, &region(symbol, role, PartKind::Fill)))
}

/// Where `region`'s area lies along `dir`: its centroid's distance along it (each ring's signed
/// area, so holes count against).
fn along(region: &MultiPolygon, dir: [f64; 2]) -> f64 {
    let (mut area, mut x, mut y) = (0.0, 0.0, 0.0);
    for ring in region.rings() {
        let p = ring.points();
        for i in 0..p.len() {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            let cross = a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64;
            area += cross;
            x += (a.x + b.x) as f64 * cross;
            y += (a.y + b.y) as f64 * cross;
        }
    }
    (x * dir[0] + y * dir[1]) / (3.0 * area)
}

/// The one expected digest of Market Town's pieces, every slot of C1's generators, the theme's
/// seeds (1 to 4): BLAKE3 of their files, in order. Byte identity across targets is the property
/// itself (R4 plan §1, E1); the gate runs this on Linux, under Wine and on the boxes. A change to
/// what a town generator draws bumps `town::VERSION` and this digest together; a change to the
/// theme file's symbol numbers changes this digest alone.
const EXPECTED: &str = "9e5414b9ce5bcd3a3d44a5d3cb6b5424f6bdc8a4b56dbaf725e64a53fdb604f6";

/// The same for the special buildings' slots (R6 C9), approved by the owner (D258) and in the pack:
/// a digest of their own, so the pieces above are seen not to change with them.
const EXPECTED_LANDMARKS: &str = "42fd11a6da0bfa758e805cc596361ef03fe1bcc07775bd2fb244e6abd6339db1";

#[test]
fn the_market_town_pieces_match_the_one_expected_digest() {
    let theme = market_town();
    let (mut pieces, mut landmarks) = (Vec::new(), Vec::new());
    for c in drawn(&theme, None, 1..=4) {
        let into = if LANDMARKS.contains(&c.generator) { &mut landmarks } else { &mut pieces };
        into.extend(c.to_bytes().unwrap());
    }
    let digest = |bytes: &[u8]| -> String { blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect() };
    assert_eq!(digest(&pieces), EXPECTED, "Market Town's piece bytes changed: on another target, or without a new VERSION");
    assert_eq!(digest(&landmarks), EXPECTED_LANDMARKS, "Market Town's special buildings' bytes changed: on another target, or without a new VERSION");
}

/// The special buildings' generators (R6 C9).
const LANDMARKS: [&str; 7] = ["town.cathedral", "town.guildhall", "town.rotunda", "town.cross", "town.mill", "town.inn", "town.abbey"];

/// E6 on the anchor sheet: its variants differ pairwise and are one family, within budget, not
/// cut by their boxes and over their footprints, under W1's thresholds.
#[test]
fn the_anchor_sheets_pieces_keep_every_relation() {
    let theme = market_town();
    let inputs: Vec<Input> = drawn(&theme, None, theme.seeds[0]..=theme.seeds[1])
        .iter()
        .map(|c| Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() })
        .collect();
    let report = check::check(&inputs, &Rules::default());
    assert!(report.passed(), "{:#?}", report.lines());
    assert_eq!(report.slots.len(), theme.slots.len(), "every slot is compared");
}

/// One light (N53): what a piece puts in shade lies away from the light the hand states. The
/// shade on its roofs (their faces whose slope runs away from the light) lies on their far side,
/// and the shade off them (the shadows it casts on the ground) lies beyond them; with the light
/// moved to the upper right or the lower left, both move with it. The buildings round a yard (the
/// inn, the abbey) are left out: their shade is spread round the yard, so where its middle lies
/// says little; they are drawn with the same blocks and cones as the others.
#[test]
fn everything_in_shade_lies_away_from_the_light() {
    let lights = [([-1.0, -1.0], [1.0, 1.0]), ([1.0, -1.0], [-1.0, 1.0]), ([-1.0, 1.0], [1.0, -1.0])];
    let mut seen = 0;
    for (light, away) in lights {
        let text = THEME.replacen("light = [-1.0, -1.0]", &format!("light = [{:.1}, {:.1}]", light[0], light[1]), 1);
        let theme = generators::from_file(text.as_bytes()).unwrap();
        for slot in [
            "town.house.small",
            "town.house.medium",
            "town.church",
            "town.hall",
            "town.tree",
            "town.cathedral",
            "town.guildhall",
            "town.rotunda",
            "town.cross",
            "town.mill",
        ] {
            for c in drawn(&theme, Some(slot), 1..=6) {
                let name = format!("{} seed {} (light towards {light:?})", c.slot, c.seed.0);
                let (shade, body) = (region(&c.symbol, Role::Shade, PartKind::Shade), bodies(&c.symbol));
                let (on, off) = (op(&shade, &body, BoolOp::Intersection), op(&shade, &body, BoolOp::Difference));
                assert!(!on.is_empty() && !off.is_empty(), "{name}: nothing in shade on it, or no shadow cast");
                assert!(along(&on, away) > along(&body, away), "{name}: its faces in shade are not the ones away from the light");
                assert!(along(&off, away) > along(&body, away), "{name}: its shadow does not fall away from the light");
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 180);
}

/// Whether a variant breaks its slot's pattern.
type Breaks<'a> = dyn Fn(&Candidate) -> bool + 'a;

/// Whether a symbol shows `role` as `kind`.
fn shows(c: &Candidate, role: Role, kind: PartKind) -> bool {
    !region(&c.symbol, role, kind).is_empty()
}

/// N56 and N-C-03: now and then a piece breaks its slot's pattern, and a row is built over time.
/// Some rows mix tiled and slate roofs and some don't; some halls carry a lantern (glass) and
/// some don't; some towers stand open (their sandstone floor shows) and some are roofed; some
/// walls have a stair (stone) up them; some bridges carry a house (a roof); some hedges are
/// broken by a gateway (two runs) or carry a tree.
#[test]
fn now_and_then_a_piece_breaks_its_pattern() {
    let theme = market_town();
    let both = |c: &Candidate| shows(c, Role::RoofTile, PartKind::Fill) && shows(c, Role::RoofSlate, PartKind::Fill);
    let roofed = |c: &Candidate| shows(c, Role::RoofTile, PartKind::Fill) || shows(c, Role::RoofSlate, PartKind::Fill);
    let runs = |c: &Candidate| region(&c.symbol, Role::Green, PartKind::Fill).polygons().len() > 1;
    let cases: [(&str, &Breaks<'_>); 11] = [
        ("town.row", &both),
        ("town.hall", &|c| shows(c, Role::Window, PartKind::Fill)),
        ("town.tower", &|c| shows(c, Role::Landmark, PartKind::Accent)),
        ("town.wall", &|c| shows(c, Role::Quay, PartKind::Fill)),
        ("town.bridge", &roofed),
        ("town.hedge", &runs),
        ("town.guildhall", &|c| shows(c, Role::Window, PartKind::Fill)),
        ("town.cross", &|c| shows(c, Role::Window, PartKind::Fill)),
        ("town.mill", &roofed),
        ("town.inn", &|c| shows(c, Role::Water, PartKind::Accent)),
        ("town.abbey", &|c| shows(c, Role::Water, PartKind::Accent)),
    ];
    for (slot, breaks) in cases {
        let found: Vec<bool> = drawn(&theme, Some(slot), 1..=24).iter().map(breaks).collect();
        assert!(found.contains(&true), "{slot}: no variant breaks the pattern");
        assert!(found.contains(&false), "{slot}: every variant breaks the pattern");
    }
}

/// A theme file that names a town parameter wrongly is refused when it is read, before any seed
/// draws. The committed one reads.
#[test]
fn a_theme_file_is_refused_at_once_for_a_wrong_town_parameter() {
    assert!(generators::from_file(THEME.as_bytes()).is_ok());
    let first = "[symbols.slot.params]\n";
    let broken = [
        ("an unknown key", THEME.replacen(first, &format!("{first}wobbly = 1.0\n"), 1)),
        ("a range out of order", THEME.replacen("width = [0.5, 0.95]", "width = [0.95, 0.5]", 1)),
        ("a house that could reach past its box", THEME.replacen("width = [0.5, 0.95]", "width = [0.5, 1.8]", 1)),
        ("a box too small for its piece", THEME.replacen("name = \"church\", size = [20480, 16384]", "name = \"church\", size = [16384, 16384]", 1)),
        ("a shadow that could fall past the box", THEME.replacen("height = [0.35, 0.5]", "height = [0.35, 2.0]", 1)),
        ("a box not a whole number of units", THEME.replacen("size = [8192, 8192] }", "size = [8000, 8000] }", 1)),
        ("two slots naming their pieces alike", THEME.replacen("name = \"hall\"", "name = \"church\"", 1)),
        ("a hand seen other than from above", THEME.replacen("view = \"top_down\"", "view = \"oblique\"", 1)),
        ("a roof preset out of range", THEME.replacen("slate = 0.3", "slate = 1.3", 1)),
        ("no roof preset for the roofed slots", THEME.replacen(ROOF, "", 1)),
        ("a slot giving its own roof", THEME.replacen("count = [1, 1]", "count = [1, 1]\nroof = { slate = 0.3 }", 1)),
        // #292's review: a round tower three units across on stubs a tenth of a unit long, in a box
        // two units wide, was read and then cut flat by its box.
        ("a tower wider than its box", THEME.replacen(TOWER, "placed = { name = \"tower\", size = [8192, 24576] }\nmasonry = { thickness = [0.05, 0.05], height = [0.1, 0.1], merlon = 0.1 }\nradius = [1.5, 1.5]\nstub = [0.1, 0.1]\nbend = 0.0\nrise = [1.0, 1.0]\nopen = 0.3\nsquare = 0.0", 1)),
    ];
    for (what, text) in broken {
        assert_ne!(text, THEME, "{what}: the fixture changed nothing");
        assert!(generators::from_file(text.as_bytes()).is_err(), "a theme file with {what} reads");
    }
}

/// The theme's tower slot's numbers, as the file gives them.
const TOWER: &str = "placed = { name = \"tower\", size = [16384, 12288] }\nmasonry = { thickness = [0.16, 0.24], height = [0.7, 1.0], merlon = 0.22 }\nradius = [0.32, 0.45]\nstub = [0.7, 1.0]\nbend = 0.03\nrise = [1.4, 1.8]\nopen = 0.3\nsquare = 0.2";

/// A cottage slot with a roof of its own, and a tree slot (not roofed).
const COTTAGE: &str = "[[symbols.slot]]\nid = \"town.house.small\"\ngenerator = \"town.house\"\n\n[symbols.slot.params]\nplaced = { name = \"house-small\", size = [8192, 8192] }\ncount = [1, 1]\nwidth = [0.5, 0.95]\ndepth = [0.4, 0.7]\nstagger = 0.0\nlean = 0.02\nwing = 0.0\nboth = 0.0\nannex = 0.45\nchimney = 0.6\nroof = { slate = 0.3, hipped = 0.6, hip = [0.5, 1.0], pitch = 0.9, eaves = 0.5, ridge = 0.7 }\n";
const TREE: &str = "[[symbols.slot]]\nid = \"town.tree\"\ngenerator = \"town.tree\"\n\n[symbols.slot.params]\nplaced = { name = \"tree\", size = [12288, 12288] }\ncrowns = [1, 3]\nradius = [0.35, 0.5]\nspread = [0.7, 1.0]\nlobes = [7, 11]\nnotch = [0.12, 0.22]\nheight = [1.6, 2.4]\n";

/// The roof style preset is the theme's alone, and checked whatever the slots (#292's review):
/// a roofed slot that gives its own roof is refused even when the theme gives no preset, and a
/// preset with an unknown key or a number out of range is refused even when no slot is roofed.
/// The palettes, seeds and hand with a tree read.
#[test]
fn the_roof_preset_is_the_themes_alone_and_always_checked() {
    let head = THEME.split(ROOF).next().unwrap();
    assert!(generators::from_file(format!("{head}{TREE}").as_bytes()).is_ok());
    let broken = [
        ("a roofed slot's own roof and no preset", format!("{head}{COTTAGE}")),
        ("a preset with an unknown key, no slot roofed", format!("{head}{ROOF}colour = 1.0\n\n{TREE}")),
        ("a preset out of range, no slot roofed", format!("{head}{}\n{TREE}", ROOF.replacen("slate = 0.3", "slate = 1.3", 1))),
        ("a roofed slot and no preset", format!("{head}{}", COTTAGE.replacen("roof = {", "# roof = {", 1))),
    ];
    for (what, text) in broken {
        assert!(generators::from_file(text.as_bytes()).is_err(), "a theme file with {what} reads");
    }
}

/// The chances a town slot may give.
const CHANCES: [&str; 34] = [
    "annex", "apse", "both", "buttress", "chapter", "chimney", "closed", "corner", "covered", "crossing", "fountain", "gap", "house", "jetty", "lantern",
    "open", "porch", "post", "ringed", "round", "shed", "sided", "single", "spire", "square", "stables", "stair", "steps", "transept", "tree", "turret",
    "well", "west", "wing",
];

/// Every chance a slot's parameters give at all made certain and every range at its far end
/// (its box aside): the drawing at its largest.
fn at_its_largest(params: &mut toml::Table) {
    for (key, value) in params.iter_mut() {
        match value {
            toml::Value::Array(r) if r.len() == 2 && key != "size" => r[0] = r[1].clone(),
            toml::Value::Float(x) if *x > 0.0 && CHANCES.contains(&key.as_str()) => *x = 1.0,
            toml::Value::Table(t) if key != "placed" => at_its_largest(t),
            _ => {}
        }
    }
}

/// The reach checks hold: at its largest, in the smallest box (whole units) its check accepts,
/// no slot's piece is cut by its box (no fill touches a side), whatever the seed.
#[test]
fn the_smallest_box_a_slot_accepts_holds_it_at_its_largest() {
    let file: toml::Table = toml::from_str(THEME).unwrap();
    let slots = file["symbols"]["slot"].as_array().unwrap().len();
    for i in 0..slots {
        let mut file = file.clone();
        let slot = &mut file["symbols"].as_table_mut().unwrap()["slot"].as_array_mut().unwrap()[i];
        let slot = slot.as_table_mut().unwrap();
        at_its_largest(slot["params"].as_table_mut().unwrap());
        let id = slot["id"].as_str().unwrap().to_owned();
        let with = |file: &toml::Table, size: [i64; 2]| {
            let mut file = file.clone();
            let s = file["symbols"].as_table_mut().unwrap()["slot"].as_array_mut().unwrap()[i].as_table_mut().unwrap();
            let placed = s["params"].as_table_mut().unwrap()["placed"].as_table_mut().unwrap();
            placed.insert("size".into(), toml::Value::Array(size.iter().map(|&q| toml::Value::Integer(q * 4096)).collect()));
            generators::from_file(toml::to_string(&file).unwrap().as_bytes()).ok()
        };
        let w = (1..=16).find(|&w| with(&file, [w, 16]).is_some()).unwrap_or_else(|| panic!("{id}: no box holds it at its largest"));
        let h = (1..=16).find(|&h| with(&file, [w, h]).is_some()).unwrap();
        let theme = with(&file, [w, h]).unwrap();
        for c in drawn(&theme, Some(&id), 1..=16) {
            let size = c.symbol.size();
            for part in c.symbol.parts() {
                if let Geometry::Fill(r) = &part.geometry
                    && let Some(b) = r.bounds()
                {
                    let clear = b.min().x > 0 && b.min().y > 0 && b.max().x < size.x && b.max().y < size.y;
                    assert!(clear, "{id} seed {} in a {w} by {h} box: a {:?} part is cut by its box", c.seed.0, part.role);
                }
            }
        }
    }
}

/// A City look has no paper: its sheet stands the pieces on the open `ground`, and each band is
/// paved `street`, its pieces spaced apart rather than piled on one another.
#[test]
fn a_city_sheet_stands_pieces_on_the_ground_and_its_bands_on_the_street() {
    let theme = market_town();
    let entries: Vec<Entry> = ["town.house.small", "town.tree"]
        .into_iter()
        .flat_map(|slot| drawn(&theme, Some(slot), 1..=3))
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
    assert_eq!(colours.first(), Some(&paint(Role::Ground)), "the cells do not stand on the ground");
    assert_eq!(colours.iter().filter(|&&c| c == paint(Role::Street)).count(), painted.strips.len(), "the bands are not paved");
    // Apart: no two of a band's drawings overlap.
    for strip in &painted.strips {
        let boxes: Vec<_> = painted.cells.iter().filter(|c| strip.numbers.contains(&c.number)).map(|c| c.on_map).collect();
        for (i, a) in boxes.iter().enumerate() {
            for b in boxes.iter().skip(i + 1) {
                let apart = a.max().x <= b.min().x || b.max().x <= a.min().x || a.max().y <= b.min().y || b.max().y <= a.min().y;
                assert!(apart, "{}: two drawings overlap on the band", strip.slot);
            }
        }
    }
}
