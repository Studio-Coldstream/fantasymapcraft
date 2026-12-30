//! Stone and Timber's second half (R4 B2), drawn from the committed theme file: E1 on its slots;
//! the six openings differ by shape, colour aside (N-S-30); the reach checks hold each slot at
//! its largest; props break their pattern now and then (N56); a wrong parameter, room preset or
//! vignette is refused on reading; and the sheet's vignette lays its floor, walls and wall shadow
//! from the presets, each opening cutting its wall.

use fantasymapcraft_base::blake3;
use fantasymapcraft_derive::{Item, Paint};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{Colour, Geometry, PartKind, Role, Symbol};
use packtool::check::Rules;
use packtool::generators::{self, Theme};
use packtool::hand::covers;
use packtool::sheet::{self, Entry};

use super::prop::{THEME, drawn, op, region, stone_and_timber};

/// B2's slots: ten props and the six openings (the double door is `opening.door` with two
/// leaves).
const B2: [&str; 16] = [
    "prop.stairs",
    "prop.ladder",
    "prop.trapdoor",
    "prop.counter",
    "prop.rack",
    "prop.rug",
    "prop.sacks",
    "prop.statue",
    "prop.sarcophagus",
    "prop.fire",
    "opening.door",
    "opening.double",
    "opening.secret",
    "opening.window",
    "opening.arch",
    "opening.portcullis",
];

/// The one expected digest of B2's slots, the theme's seeds (1 to 4): BLAKE3 of their files, in
/// this order. As B1's: a change to what a generator draws bumps `prop::VERSION` with it.
const EXPECTED: &str = "28a65d5cccce157fd8a87c3b6bb6854edcdf125dcd52d030aa64147749f1e685";

#[test]
fn the_second_half_matches_the_one_expected_digest() {
    let theme = stone_and_timber();
    let mut bytes = Vec::new();
    for slot in B2 {
        for c in drawn(&theme, Some(slot), 1..=4) {
            bytes.extend(c.to_bytes().unwrap());
        }
    }
    let digest: String = blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPECTED, "B2's bytes changed: on another target, or without a new VERSION");
}

/// What a symbol fills, whatever the role (its shape with the colour taken away), moved so its
/// anchor is the origin.
fn silhouette(symbol: &Symbol) -> MultiPolygon {
    let a = symbol.anchor();
    let mut out = MultiPolygon::empty();
    for part in symbol.parts() {
        if let Geometry::Fill(r) = &part.geometry {
            let loops: Vec<Vec<GridPoint>> = r.rings().map(|ring| ring.points().iter().map(|p| GridPoint::new(p.x - a.x, p.y - a.y)).collect()).collect();
            let shape = MultiPolygon::from_loops(&loops, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap();
            out = if out.is_empty() { shape } else { op(&out, &shape, BoolOp::Union) };
        }
    }
    out
}

fn iou(a: &MultiPolygon, b: &MultiPolygon) -> i128 {
    let inter = op(a, b, BoolOp::Intersection).twice_area();
    let union = op(a, b, BoolOp::Union).twice_area();
    inter * 1000 / union.max(1)
}

/// The theme with every opening in one frame: the same wall and jambs, a one-cell gap for the
/// single openings and a two-cell one for the wide ones, nothing standing ajar. What is left to
/// tell them apart is their shape (and their colours, which a silhouette does not see).
fn one_frame() -> Theme {
    let mut file: toml::Table = toml::from_str(THEME).unwrap();
    for slot in file["symbols"].as_table_mut().unwrap()["slot"].as_array_mut().unwrap() {
        let slot = slot.as_table_mut().unwrap();
        let id = slot["id"].as_str().unwrap().to_owned();
        if !id.starts_with("opening.") {
            continue;
        }
        let params = slot["params"].as_table_mut().unwrap();
        let gap = if ["opening.double", "opening.arch", "opening.portcullis"].contains(&id.as_str()) { 1.6 } else { 0.85 };
        params.insert("gap".into(), toml::Value::try_from([gap, gap]).unwrap());
        for key in ["jamb", "pier"] {
            if params.contains_key(key) {
                params.insert(key.into(), toml::Value::try_from([0.14, 0.14]).unwrap());
            }
        }
        if params.contains_key("ajar") {
            params.insert("ajar".into(), toml::Value::Float(0.0));
        }
    }
    generators::from_file(toml::to_string(&file).unwrap().as_bytes()).unwrap()
}

/// N-S-30, 05's "secret doors and notes differ by shape": with every opening in the same frame,
/// shut, and its colours taken away, no two kinds come out alike: every pair of different kinds,
/// at any of the shipped seeds, overlaps below E6's copy ceiling (a door recoloured as a secret
/// door would overlap the door nearly whole).
#[test]
fn the_six_openings_differ_by_shape_not_colour() {
    let theme = one_frame();
    let ceiling = i128::from(Rules::default().copy_ceiling);
    let kinds: Vec<(&str, Vec<MultiPolygon>)> =
        B2.iter().filter(|s| s.starts_with("opening.")).map(|&s| (s, drawn(&theme, Some(s), 1..=4).iter().map(|c| silhouette(&c.symbol)).collect())).collect();
    assert_eq!(kinds.len(), 6);
    for (i, (a, sa)) in kinds.iter().enumerate() {
        for (b, sb) in kinds.iter().skip(i + 1) {
            for x in sa {
                for y in sb {
                    let o = iou(x, y);
                    assert!(o < ceiling, "{a} and {b} have one shape ({o} per mille): told apart by colour alone");
                }
            }
        }
    }
}

/// The chances a B2 slot may give (a stair's `wall` only on a prop: an opening's is its wall's
/// thickness).
const CHANCES: [&str; 17] =
    ["ajar", "cauldron", "corner", "fold", "headless", "lying", "missing", "open", "oval", "rope", "shield", "spill", "spit", "staff", "step", "wings", "wood"];

/// Every range of a slot's parameters at its far end (its box aside) and every chance set to
/// `chance`.
fn at_its_largest(params: &mut toml::Table, prop: bool, chance: f64) {
    for (key, value) in params.iter_mut() {
        match value {
            toml::Value::Array(r) if r.len() == 2 && key != "size" => r[0] = r[1].clone(),
            // A rung goes missing at most every other time.
            toml::Value::Float(x) if CHANCES.contains(&key.as_str()) || (prop && key == "wall") => *x = if key == "missing" { 0.5 * chance } else { chance },
            _ => {}
        }
    }
}

/// The reach checks hold: with every range at its far end and every chance certain (and then
/// none taken), in the smallest box of whole cells its check accepts, no part of a B2 slot is cut
/// by its box, whatever the seed.
#[test]
fn the_smallest_box_a_slot_accepts_holds_it_at_its_largest() {
    let file: toml::Table = toml::from_str(THEME).unwrap();
    let slots = file["symbols"]["slot"].as_array().unwrap().clone();
    for (i, slot) in slots.iter().enumerate() {
        let id = slot["id"].as_str().unwrap().to_owned();
        if !B2.contains(&id.as_str()) {
            continue;
        }
        for chance in [1.0, 0.0] {
            let mut file = file.clone();
            let s = file["symbols"].as_table_mut().unwrap()["slot"].as_array_mut().unwrap()[i].as_table_mut().unwrap();
            at_its_largest(s["params"].as_table_mut().unwrap(), id.starts_with("prop."), chance);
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
            for c in drawn(&theme, Some(&id), 1..=12) {
                let size = c.symbol.size();
                for part in c.symbol.parts() {
                    if let Geometry::Fill(r) = &part.geometry
                        && let Some(b) = r.bounds()
                    {
                        let clear = b.min().x > 0 && b.min().y > 0 && b.max().x < size.x && b.max().y < size.y;
                        assert!(clear, "{id} seed {} in a {w} by {h} box (chances {chance}): a {:?} part is cut by its box", c.seed.0, part.role);
                    }
                }
            }
        }
    }
}

/// N56: now and then a prop or an opening breaks its slot's pattern, and not always: trapdoors
/// and sarcophagi stand open (their dark inside shows), fires have a cauldron or a spit of iron,
/// stairs are timber, racks have a shield (its iron rim), rugs are oval, doors stand ajar (the
/// leaf out past the wall's line).
#[test]
fn now_and_then_a_b2_prop_breaks_its_pattern() {
    let theme = stone_and_timber();
    let wall = 0.28 * 4096.0;
    let across = |c: &packtool::generators::Candidate| {
        let leaf = region(&c.symbol, Role::Wood, PartKind::Fill);
        let b = leaf.bounds().unwrap();
        let a = c.symbol.anchor();
        (b.max().y - a.y).max(a.y - b.min().y) as f64 > wall
    };
    let shows = |c: &packtool::generators::Candidate, role: Role, kind: PartKind| !region(&c.symbol, role, kind).is_empty();
    type Breaks<'a> = dyn Fn(&packtool::generators::Candidate) -> bool + 'a;
    let cases: [(&str, &Breaks<'_>); 7] = [
        ("prop.trapdoor", &|c| shows(c, Role::Wall, PartKind::Accent)),
        ("prop.sarcophagus", &|c| shows(c, Role::Wall, PartKind::Accent)),
        ("prop.fire", &|c| shows(c, Role::Metal, PartKind::Fill)),
        ("prop.stairs", &|c| shows(c, Role::Wood, PartKind::Fill)),
        ("prop.rack", &|c| shows(c, Role::Metal, PartKind::Accent)),
        ("prop.rug", &|c| region(&c.symbol, Role::Accent, PartKind::Fill).rings().map(|r| r.points().len()).max().unwrap_or(0) > 20),
        ("opening.door", &across),
    ];
    for (slot, breaks) in cases {
        let found: Vec<bool> = drawn(&theme, Some(slot), 1..=24).iter().map(breaks).collect();
        assert!(found.contains(&true), "{slot}: no variant breaks the pattern");
        assert!(found.contains(&false), "{slot}: every variant breaks the pattern");
    }
}

/// A theme file with a wrong B2 parameter, room preset or vignette is refused on reading; the
/// committed one reads.
#[test]
fn a_theme_file_is_refused_at_once_for_a_wrong_b2_parameter() {
    assert!(generators::from_file(THEME.as_bytes()).is_ok());
    let market = include_str!("../../../themes/market-town/theme.toml");
    assert!(generators::from_file(market.as_bytes()).is_ok());
    let broken = [
        ("a door whose leaf could swing past its box", THEME.replacen("swing = [0.05, 0.16]", "swing = [0.05, 0.2]", 1)),
        // Codex's review of #308 (P2): a thick leaf part way open reaches past the box along the
        // wall (about 0.53 of a cell from the anchor in a box one cell wide), though its gap and
        // jambs, and its leaf shut or at the widest swing, stay inside.
        ("a thick leaf that passes its box part way open", THEME.replacen(DOOR, DOOR_PAST, 1)),
        // A leaf in a thinner wall free to swing from shut to 0.18 of a turn: its reach along the
        // wall peaks part way (about 0.48 of a cell), where neither end shows it (0.35 shut, 0.35
        // at its widest).
        (
            "a thick leaf whose reach peaks between shut and its widest swing",
            THEME.replacen(DOOR, &DOOR_PAST.replacen("wall = 0.6", "wall = 0.5", 1).replacen("swing = [0.105, 0.105]", "swing = [0.0, 0.18]", 1), 1),
        ),
        ("a secret door's mark that could pass its box", THEME.replacen("mark = [0.28, 0.36]", "mark = [0.28, 0.6]", 1)),
        ("a counter in too small a box", THEME.replacen("name = \"counter\", size = [16384, 16384]", "name = \"counter\", size = [12288, 12288]", 1)),
        ("a fire whose shadow could pass its box", THEME.replacen("ring = [0.28, 0.38]", "ring = [0.28, 0.7]", 1)),
        ("an arch whose overhead bands meet", THEME.replacen("band = [0.04, 0.07]", "band = [0.04, 0.15]", 1)),
        ("a preset out of range", THEME.replacen("flags = [1, 2]", "flags = [0, 2]", 1)),
        ("a preset with an unknown key", THEME.replacen("[symbols.presets.wall_cap]\n", "[symbols.presets.wall_cap]\ncolour = 1.0\n", 1)),
        ("a wall cap past the wall", THEME.replacen("width = 0.22\ninset = 0.12", "width = 0.22\ninset = 0.9", 1)),
        ("a vignette naming no slot", THEME.replacen("slot = \"prop.rug\", seed = 1", "slot = \"prop.carpet\", seed = 1", 1)),
        ("a vignette turning past three quarters", THEME.replacen("at = [9.0, 3.0], turn = 1", "at = [9.0, 3.0], turn = 4", 1)),
        ("a vignette placing outside its room", THEME.replacen("at = [9.0, 3.0], turn = 1", "at = [9.5, 3.0], turn = 1", 1)),
        ("a vignette without the presets", strip_presets(THEME)),
        (
            "presets in a City theme",
            market.replacen("[symbols.roof]", "[symbols.presets.joint]\nflags = [1, 2]\nwidth = 0.025\njitter = 0.12\n\n[symbols.roof]", 1),
        ),
    ];
    for (what, text) in broken {
        assert!(text != THEME && text != market, "{what}: the fixture changed nothing");
        assert!(generators::from_file(text.as_bytes()).is_err(), "a theme file with {what} reads");
    }
}

/// The door slot's numbers as the theme file gives them, and Codex's probe of them.
const DOOR: &str = "placed = { name = \"door\", size = [8192, 8192] }\nwall = 0.28\ngap = [0.75, 0.95]\njamb = [0.1, 0.16]\nleaves = 1\nleaf = [0.3, 0.42]\najar = 0.5\nswing = [0.05, 0.16]";
const DOOR_PAST: &str = "placed = { name = \"door\", size = [4096, 8192] }\nwall = 0.6\ngap = [0.7, 0.7]\njamb = [0.05, 0.05]\nleaves = 1\nleaf = [0.9, 0.9]\najar = 1.0\nswing = [0.105, 0.105]";

/// The theme file without its `[symbols.presets]`.
fn strip_presets(text: &str) -> String {
    let mut file: toml::Table = toml::from_str(text).unwrap();
    file["symbols"].as_table_mut().unwrap().remove("presets");
    toml::to_string(&file).unwrap()
}

/// The colour `role` is painted in.
fn colour(theme: &Theme, role: Role) -> Colour {
    match theme.palette.as_ref().unwrap().paint(role) {
        Some(fantasymapcraft_pack::Paint::Colour(c)) => *c,
        _ => panic!("{role:?} is not a colour"),
    }
}

/// The vignette's items: each with its colour and region, in drawing order.
fn vignette(theme: &Theme) -> (packtool::sheet::Sheet, Vec<(Colour, MultiPolygon)>) {
    let entries: Vec<Entry> =
        drawn(theme, Some("prop.rug"), 1..=2).into_iter().map(|c| Entry { source: format!("{}/{}", c.slot, c.file_name()), symbol: c.symbol }).collect();
    let sheet = sheet::build_for(theme, &entries).unwrap();
    let band = sheet.vignette.expect("a vignette");
    let items = sheet
        .list
        .items()
        .iter()
        .filter_map(|i| match i {
            Item::Path { geom, paint: Paint::Solid(c), .. } => {
                let b = geom.bounds()?;
                (b.min().y >= band.min().y && b.max().y <= band.max().y).then(|| (*c, (**geom).clone()))
            }
            _ => None,
        })
        .collect();
    (sheet, items)
}

/// The sheet's vignette is drawn from the room presets, below every band: each opening cuts its
/// wall (the walls fall into as many pieces as there are openings, and stay one ring with none);
/// the joints keep every cell's own lines (cell-aligned, N-B-11); and the wall shadow is wider along
/// the walls the light comes over than along those it falls on, whichever way it comes.
#[test]
fn the_vignette_lays_the_room_from_the_presets_and_cuts_a_wall_for_each_opening() {
    let theme = stone_and_timber();
    let (sheet, items) = vignette(&theme);
    let band = sheet.vignette.unwrap();
    assert!(sheet.strips.iter().all(|s| s.band.max().y <= band.min().y), "the vignette is not below the bands");
    let (wall, cap, joint, shadow) = (colour(&theme, Role::Wall), colour(&theme, Role::WallCap), colour(&theme, Role::Joint), colour(&theme, Role::Shadow));
    // The walls: the largest wall-coloured item (jambs and dark insides share the colour).
    let largest = |items: &[(Colour, MultiPolygon)]| items.iter().filter(|(c, _)| *c == wall).map(|(_, r)| r.clone()).max_by_key(|r| r.twice_area()).unwrap();
    let walls = largest(&items);
    assert!(items.iter().any(|(c, _)| *c == cap), "no wall cap");
    let v = theme.vignette.as_ref().unwrap();
    let openings = v.place.iter().filter(|p| p.slot.starts_with("opening.")).count();
    assert_eq!(walls.polygons().len(), openings, "each opening does not cut its wall");
    let mut none = theme.clone();
    none.vignette.as_mut().unwrap().place.retain(|p| !p.slot.starts_with("opening."));
    let (_, items) = vignette(&none);
    let uncut = largest(&items);
    assert_eq!(uncut.polygons().len(), 1, "with no opening the walls are not one ring");
    // The joints: every cell's own lines lie on them, a third of the way along each side.
    let (_, items) = vignette(&theme);
    let joints = &items.iter().find(|(c, _)| *c == joint).expect("joints").1;
    let floor = items.iter().find(|(c, _)| *c == shadow).unwrap().1.bounds().unwrap();
    let t = (v.wall * 4096.0) as i64;
    let origin = GridPoint::new(floor.min().x - t / 2, floor.min().y - t / 2);
    for i in 1..i64::from(v.room[0]) {
        for k in 1..i64::from(v.room[1]) {
            for p in [GridPoint::new(origin.x + i * 4096, origin.y + k * 4096 - 1365), GridPoint::new(origin.x + i * 4096 - 1365, origin.y + k * 4096)] {
                assert!(covers(joints, p), "the joints miss the lines of cell ({i}, {k})");
            }
        }
    }
    // The wall shadow: its widest band, across the room's middle, is deeper under the wall the
    // light comes over (from the upper left: the top) than over the wall it falls on.
    let depth = |theme: &Theme| {
        let (_, items) = vignette(theme);
        let widest = items.iter().find(|(c, _)| *c == shadow).unwrap().1.clone();
        let b = widest.bounds().unwrap();
        let mid = (b.min().x + b.max().x) / 2;
        let line = MultiPolygon::from_loops(
            &[[GridPoint::new(mid - 8, b.min().y), GridPoint::new(mid - 8, b.max().y), GridPoint::new(mid + 8, b.max().y), GridPoint::new(mid + 8, b.min().y)]],
            &fantasymapcraft_base::Limits::default(),
            &BooleanBudget::default(),
        )
        .unwrap();
        let cut = op(&widest, &line, BoolOp::Intersection);
        let mut parts: Vec<(i64, i64)> = cut.polygons().iter().map(|p| p.outer().bounds()).map(|r| (r.min().y, r.max().y - r.min().y)).collect();
        parts.sort();
        (parts.first().unwrap().1, parts.last().unwrap().1)
    };
    let (top, bottom) = depth(&theme);
    assert!(top > bottom, "the shadow is not deeper under the wall the light comes over ({top} against {bottom})");
    let moved = generators::from_file(THEME.replacen("light = [-1.0, -1.0]", "light = [-1.0, 1.0]", 1).as_bytes()).unwrap();
    let (top, bottom) = depth(&moved);
    assert!(top < bottom, "the shadow does not follow the light ({top} against {bottom})");
}

/// D149, the owner's comment on rugs 41–44: a rug's corner is turned over rarely (at most one of
/// the four shipped rugs), and where it is, the rug ends at the fold. Past the fold line (beyond
/// the pen's reach of it) nothing of the rug is drawn, neither field, border, fringe nor any line;
/// the flap lying back over the rug shows its plain back, not the border's colour.
#[test]
fn a_folded_corner_cuts_the_rug_at_its_fold() {
    let theme = stone_and_timber();
    let rugs = drawn(&theme, Some("prop.rug"), 1..=72);
    let folded: Vec<_> = rugs.iter().filter(|c| !region(&c.symbol, Role::Wood, PartKind::Fill).is_empty()).collect();
    assert!(!folded.is_empty(), "no rug in 72 has a corner turned over");
    assert!(folded.iter().filter(|c| c.seed.0 <= 4).count() <= 1, "more than one of the four shipped rugs is folded");
    let pen = 300.0;
    for c in folded {
        let name = format!("rug seed {}", c.seed.0);
        let flap = region(&c.symbol, Role::Wood, PartKind::Fill);
        let points: Vec<[f64; 2]> = flap.rings().next().unwrap().points().iter().map(|p| [p.x as f64, p.y as f64]).collect();
        // The fold line: the flap's longest side; the corner it came from: its third point mirrored.
        let d2 = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
        let (mut a, mut z) = (points[0], points[1]);
        for (i, &p) in points.iter().enumerate() {
            for &q in &points[i + 1..] {
                if d2(p, q) > d2(a, z) {
                    (a, z) = (p, q);
                }
            }
        }
        let d = [z[0] - a[0], z[1] - a[1]];
        let len = d2(a, z).sqrt();
        let mut n = [-d[1] / len, d[0] / len];
        let tip = points
            .iter()
            .copied()
            .max_by(|p, q| ((p[0] - a[0]) * n[0] + (p[1] - a[1]) * n[1]).abs().total_cmp(&((q[0] - a[0]) * n[0] + (q[1] - a[1]) * n[1]).abs()))
            .unwrap();
        if (tip[0] - a[0]) * n[0] + (tip[1] - a[1]) * n[1] > 0.0 {
            n = [-n[0], -n[1]];
        }
        // Past the fold, from the pen's reach of the line to a cell beyond, along it and a half again.
        let at = |p: [f64; 2], along: f64, out: f64| GridPoint::new((p[0] + d[0] * along + n[0] * out) as i64, (p[1] + d[1] * along + n[1] * out) as i64);
        let past = MultiPolygon::from_loops(
            &[[at(a, -0.5, pen), at(z, 0.5, pen), at(z, 0.5, pen + 4096.0), at(a, -0.5, pen + 4096.0)]],
            &fantasymapcraft_base::Limits::default(),
            &BooleanBudget::default(),
        )
        .unwrap();
        for (role, kind) in [(Role::Accent, PartKind::Fill), (Role::WallCap, PartKind::Fill), (Role::WallCap, PartKind::Accent), (Role::Ink, PartKind::Ink)] {
            let r = region(&c.symbol, role, kind);
            let over = if r.is_empty() { 0 } else { op(&r, &past, BoolOp::Intersection).twice_area() };
            assert_eq!(over, 0, "{name}: its {role:?} {kind:?} is drawn past the fold");
        }
        let border = region(&c.symbol, Role::WallCap, PartKind::Accent);
        let under = if border.is_empty() { 0 } else { op(&border, &flap, BoolOp::Intersection).twice_area() };
        assert_eq!(under, 0, "{name}: the border shows through the flap");
        assert!(
            region(&c.symbol, Role::WallCap, PartKind::Fill).is_empty()
                || op(&region(&c.symbol, Role::WallCap, PartKind::Fill), &flap, BoolOp::Intersection).twice_area() == 0,
            "{name}: the flap is the border's colour"
        );
    }
}
