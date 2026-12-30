//! The ink generators (R4 W1, W2): Parchment's terrain, settlements, landmarks and compass roses,
//! drawn from the committed theme file (`pipelines/themes/parchment/theme.toml`). W1's: E1 on every
//! terrain slot; E6 on the anchor sheet's seeds; a
//! shade that is a face of its body on the side away from the light (N53); variants that break
//! their own pattern now and then (N56); range pieces that rise and fall; a theme file refused at
//! once for a wrong parameter; a theme file's sheet painted in its palette. W2's (below the
//! terrain's): E1 on every place slot; shade away from the light; settlements that grow; landmarks
//! that break their pattern; the sheet's band beside approved terrain.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::blake3;
use fantasymapcraft_derive::{Item, Paint};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_pack::{Geometry, PartKind, Role, Symbol};
use packtool::check::{self, Input, Rules};
use packtool::generators::{self, Candidate, Theme};
use packtool::hand::{covers, rect};
use packtool::policy::Repo;
use packtool::sheet::{self, Entry};

const THEME: &str = include_str!("../../../themes/parchment/theme.toml");

fn parchment() -> Theme {
    generators::theme(&Repo::here().unwrap(), "parchment").unwrap()
}

/// What stands along the ways and lies on the ground between (`ink.wayside`), held on its own below.
fn wayside(slot: &generators::Slot) -> bool {
    slot.generator.id == packtool::generators::ink::wayside::ID
}

/// The drawings of D274, beside the older ones of their kind: a digest of their own, below.
const ALTERNATIVES: [&str; 3] = ["landmark.bridge.timber", "terrain.hill.soft", "terrain.mountain.low"];

fn alternative(slot: &generators::Slot) -> bool {
    ALTERNATIVES.contains(&&*slot.id)
}

/// The drawings for valleys and farmland (`ink.vale`), held with the pencil's in `vale.rs`.
fn vale(slot: &generators::Slot) -> bool {
    slot.generator.id == packtool::generators::ink::vale::ID
}

/// The terrain and the trees: W1's slots, and D274's low mountain and soft hill.
fn terrain(theme: &Theme) -> Vec<&generators::Slot> {
    theme.slots.iter().filter(|s| !wayside(s) && !vale(s)).filter(|s| s.id.starts_with("terrain.") || s.id.starts_with("tree.")).collect()
}

fn drawn(theme: &Theme, slot: &str, seeds: impl IntoIterator<Item = u64>) -> Vec<Candidate> {
    let seeds: Vec<Seed> = seeds.into_iter().map(Seed).collect();
    generators::generate(theme, Some(slot), &seeds).unwrap()
}

fn region(symbol: &Symbol, role: Role, kind: PartKind) -> MultiPolygon {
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

/// What stands in the light: its fill in the land's colour or in the paper's.
fn body(symbol: &Symbol) -> MultiPolygon {
    op(&region(symbol, Role::Ground, PartKind::Fill), &region(symbol, Role::Paper, PartKind::Fill), BoolOp::Union)
}

fn op(a: &MultiPolygon, b: &MultiPolygon, how: BoolOp) -> MultiPolygon {
    boolean(a, b, how, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap()
}

/// The one expected digest of Parchment's terrain, W1's slots, the theme's seeds (1 to 6):
/// BLAKE3 of their files, in order. Byte identity across targets is the property itself (R4 plan
/// §1, E1); the gate runs this on Linux, under Wine and on the boxes. A change to what an ink
/// generator draws bumps its `VERSION` and this digest together; a change to the theme file's
/// symbol numbers changes this digest alone.
const EXPECTED: &str = "bf482d8b7b48bf7166781e8ce74974d1ba3cd9a123f1133346ac79ff3ed447fa";

#[test]
fn the_parchment_terrain_matches_the_one_expected_digest() {
    let theme = parchment();
    let candidates: Vec<Candidate> =
        terrain(&theme).iter().filter(|s| !alternative(s)).flat_map(|s| drawn(&theme, &s.id, theme.seeds[0]..=theme.seeds[1])).collect();
    let mut bytes = Vec::new();
    for c in &candidates {
        bytes.extend(c.to_bytes().unwrap());
    }
    let digest: String = blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPECTED, "Parchment's terrain bytes changed: on another target, or without a new VERSION");
}

/// E6 on the anchor sheets (W1's terrain, W2's places, each slot at its own seeds): their
/// variants differ pairwise and are one family, within budget and over their footprints, under
/// the thresholds calibrated on W1's.
#[test]
fn the_anchor_sheets_variants_keep_every_relation() {
    let theme = parchment();
    let inputs: Vec<Input> = generators::generate_default(&theme, None)
        .unwrap()
        .iter()
        .map(|c| Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() })
        .collect();
    let rules = Rules::default();
    let report = check::check(&inputs, &rules);
    assert!(report.passed(), "{:#?}", report.lines());
    assert_eq!(report.slots.len(), theme.slots.len(), "every slot is compared");
    for s in &report.slots {
        let (lo, hi) = s.overlap.unwrap();
        // Strokes alone have no body to overlap: the places they fill are held.
        let lo = s.place.unwrap_or(lo);
        assert!(rules.family_floor <= lo && hi < rules.copy_ceiling, "{}: the overlaps lie between the floor and the ceiling", s.slot);
    }
}

/// The share of `body`'s area, right (or left) of `x`, that `shade` covers, per mille.
fn covered(shade: &MultiPolygon, body: &MultiPolygon, x: i64, right: bool) -> i128 {
    let b = body.bounds().unwrap();
    let (x0, x1) = if right { (x, b.max().x + 1) } else { (b.min().x - 1, x) };
    let half = rect(GridPoint::new(x0, b.min().y - 1), GridPoint::new(x1, b.max().y + 1)).unwrap();
    let area = op(body, &half, BoolOp::Intersection).twice_area();
    if area == 0 { 0 } else { op(shade, &half, BoolOp::Intersection).twice_area() * 1000 / area }
}

/// N53: a symbol's shade is a face of its body (inside it, never past its outline as a moved
/// copy would be), and on the side away from the light: it covers more of the body's right half
/// than of its left (for a lone peak, a hill and the trees; a range piece's peaks are lone peaks'
/// faces side by side).
#[test]
fn every_shade_is_a_face_of_its_body_away_from_the_light() {
    let theme = parchment();
    for slot in terrain(&theme) {
        let (body_role, shade_role) = if slot.id.starts_with("tree.") { (Role::Forest, Role::ForestShade) } else { (Role::Ground, Role::Shade) };
        for c in drawn(&theme, &slot.id, 1..=24) {
            let (body, shade) = (region(&c.symbol, body_role, PartKind::Fill), region(&c.symbol, shade_role, PartKind::Shade));
            let name = format!("{} seed {}", slot.id, c.seed.0);
            assert!(!shade.is_empty(), "{name}: no shade");
            // Past the body by nothing more than the integer booleans' rounding to the grid (a
            // thousandth of the shade); a moved copy reaches out by its offset all along its arcs.
            let past = op(&shade, &body, BoolOp::Difference).twice_area();
            assert!(past * 1000 <= shade.twice_area(), "{name}: the shade reaches past the body ({past} of {})", shade.twice_area());
            // A range piece is several peaks, each drawn as a lone peak is: the side is held
            // on the lone peaks.
            if slot.id.starts_with("terrain.range.") {
                continue;
            }
            let b = body.bounds().unwrap();
            let mid = (b.min().x + b.max().x) / 2;
            assert!(covered(&shade, &body, mid, true) > covered(&shade, &body, mid, false), "{name}: the shade is not on the side away from the light");
        }
    }
}

/// N56: now and then a variant breaks its slot's pattern: some peaks have a lesser summit (a
/// second shaded face) and some do not; some hills have a second hump and some do not.
#[test]
fn now_and_then_a_variant_breaks_its_pattern() {
    let theme = parchment();
    for slot in ["terrain.mountain", "terrain.hill"] {
        let faces: Vec<usize> = drawn(&theme, slot, 1..=24).iter().map(|c| region(&c.symbol, Role::Shade, PartKind::Shade).polygons().len()).collect();
        assert!(faces.contains(&1), "{slot}: every variant breaks the pattern: {faces:?}");
        assert!(faces.iter().any(|&n| n > 1), "{slot}: no variant breaks the pattern: {faces:?}");
    }
}

/// Where the highest point of a symbol's body (its least `y`) stands across its box, per mille of
/// the box's width.
fn summit(symbol: &Symbol) -> i64 {
    let body = region(symbol, Role::Ground, PartKind::Fill);
    let top = body.rings().flat_map(|r| r.points().iter().copied()).min_by_key(|p| (p.y, p.x)).unwrap();
    top.x * 1000 / symbol.size().x
}

/// A range laid as left, middles, right rises, runs and falls: a left piece's highest summit
/// stands right of its middle, a right piece's left of it.
#[test]
fn range_pieces_rise_from_the_left_and_fall_to_the_right() {
    let theme = parchment();
    for c in drawn(&theme, "terrain.range.left", 1..=12) {
        assert!(summit(&c.symbol) > 500, "left piece, seed {}: its highest summit is not on its right", c.seed.0);
    }
    for c in drawn(&theme, "terrain.range.right", 1..=12) {
        assert!(summit(&c.symbol) < 500, "right piece, seed {}: its highest summit is not on its left", c.seed.0);
    }
}

/// A theme file that names a parameter wrongly is refused when it is read, before any seed draws:
/// among them numbers that could put a drawing past its box (it would be cut flat there), a back
/// peak's base above its footprint, a light the ink hand does not shade for, two slots whose
/// symbols would share names, a slot's own seeds reversed and a symbol to stand beside that no
/// slot gives. The committed one reads.
#[test]
fn a_theme_file_is_refused_at_once_for_a_wrong_parameter() {
    assert!(generators::from_file(THEME.as_bytes()).is_ok());
    let first_slot = "[symbols.slot.params]\n";
    let broken = [
        ("an unknown key", THEME.replacen(first_slot, &format!("{first_slot}wobbly = 1.0\n"), 1)),
        ("a range out of order", THEME.replacen("width = [9500.0, 13500.0]", "width = [13500.0, 9500.0]", 1)),
        ("its own hand", THEME.replacen(first_slot, &format!("{first_slot}hand = {{}}\n"), 1)),
        ("its own slot", THEME.replacen(first_slot, &format!("{first_slot}slot = \"terrain.other\"\n"), 1)),
        ("an unknown generator", THEME.replacen("generator = \"ink.mountain\"", "generator = \"ink.volcano\"", 1)),
        ("a slot twice", THEME.replacen("id = \"terrain.hill\"", "id = \"terrain.mountain\"", 1)),
        ("a hand out of range", THEME.replacen("weight = 300.0", "weight = -1.0", 1)),
        ("light from the upper right", THEME.replacen("light = [-1.0, -1.0]", "light = [1.0, -1.0]", 1)),
        ("two slots naming their symbols alike", THEME.replacen("name = \"range-middle\"", "name = \"range-left\"", 1)),
        ("a lesser hill that could stand past the box", THEME.replacen("twin_offset = [0.2, 0.38]", "twin_offset = [0.2, 0.6]", 1)),
        ("a back peak lifted above the footprint", THEME.replacen("depth = 0.016", "depth = 0.035", 1)),
        ("a low mountain too tall for its box", THEME.replacen("aspect = [0.27, 0.38]", "aspect = [0.27, 0.48]", 1)),
        ("a lesser soft hill that could stand past the box", THEME.replacen("twin_offset = [0.26, 0.38]", "twin_offset = [0.26, 0.5]", 1)),
        ("a crown that could reach past the box", THEME.replacen("lean = 0.12", "lean = 0.3", 1)),
        ("a conifer that could reach past the box", THEME.replacen("width = [0.26, 0.4]", "width = [0.26, 0.48]", 1)),
        ("a walled town that could spread past the box", THEME.replacen("spread = [0.7, 0.82]", "spread = [0.7, 0.98]", 1)),
        ("a castle too tall for its box", THEME.replacen("height = [0.5, 0.68]", "height = [0.5, 0.9]", 1)),
        ("a compass rose off its box's centre", THEME.replacen("base_y = 8192, footprint = 7680", "base_y = 9216, footprint = 7168", 1)),
        ("a slot's own seeds out of order", THEME.replacen("seeds = [1, 4]", "seeds = [4, 1]", 1)),
        // Refused before any is drawn or collected: a range of more seeds than `gen` runs.
        ("a slot's own seeds past the most a run draws", THEME.replacen("seeds = [1, 4]", "seeds = [0, 9223372036854775807]", 1)),
        ("the theme's seeds past the most a run draws", THEME.replacen("seeds = [1, 6]", "seeds = [1, 1025]", 1)),
        ("a symbol to stand beside that no slot gives", THEME.replacen("{ slot = \"terrain.hill\", seed = 2 }", "{ slot = \"terrain.volcano\", seed = 2 }", 1)),
    ];
    for (what, text) in broken {
        assert_ne!(text, THEME, "{what}: the fixture changed nothing");
        assert!(generators::from_file(text.as_bytes()).is_err(), "a theme file with {what} reads");
    }
    // Market Town's palettes without its `[symbols]` table (C1's).
    let palettes_only = include_str!("../../../themes/market-town/theme.toml").split("\n[symbols]").next().unwrap();
    assert!(generators::from_file(palettes_only.as_bytes()).is_err(), "a theme file without symbols gives a theme");
}

/// A theme file's sheet paints each role in its colour palette: the forest green and the ink of
/// Parchment's palette, which the fixed table lacks.
#[test]
fn a_theme_files_sheet_paints_its_palette() {
    let theme = parchment();
    let entries: Vec<Entry> = drawn(&theme, "tree.broadleaf", 1..=2).into_iter().map(|c| Entry { source: c.file_name(), symbol: c.symbol }).collect();
    let palette = theme.palette.as_ref().unwrap();
    let colours = |s: &sheet::Sheet| -> Vec<fantasymapcraft_pack::Colour> {
        s.list.items().iter().filter_map(|i| if let Item::Path { paint: Paint::Solid(c), .. } = i { Some(*c) } else { None }).collect()
    };
    for role in [Role::Forest, Role::Ink] {
        let Some(fantasymapcraft_pack::Paint::Colour(want)) = palette.paint(role) else { panic!("{role:?} is not a colour") };
        assert!(colours(&sheet::build_painted(&entries, Some(palette)).unwrap()).contains(want), "{role:?} is not painted in the palette's colour");
        assert!(!colours(&sheet::build(&entries).unwrap()).contains(want), "the fixed table already paints {role:?} so");
    }
}

/// A theme file's cells are approved and rebuilt as the built-in themes' are: `accept` reads the
/// theme through the input checks, compares the sheet painted in its palette (with its band
/// beside the theme's chosen symbols), keeps the slot's
/// snapshot (its hand and slot in it), and `build` and `check` rebuild the symbols from it with
/// the tool's own generators. The pack holds `pack.toml` and the symbols only, with no palette, as
/// packs/world-parchment/ will until `palette.srgb` (#227). In a repository of the test's own
/// (`records`' fixture).
#[test]
fn a_theme_files_cells_are_approved_and_rebuild() {
    let f = crate::records::fresh("ink-accept");
    let themes = f.path("pipelines/themes/parchment");
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::write(themes.join("theme.toml"), THEME).unwrap();
    let theme = generators::theme(&f.repo, "parchment").unwrap();
    let out = packtool::out::Out::new(&f.path("target/pipeline"), None).unwrap();
    generators::write(&out, &theme, &generators::generate(&theme, Some("tree.conifer"), &[Seed(1), Seed(2)]).unwrap()).unwrap();
    let dir = generators::candidates_dir(out.path(), &theme);
    sheet::write(&sheet::build_for(&theme, &sheet::read(&dir).unwrap()).unwrap(), &theme.id, &out).unwrap();
    let accepted =
        packtool::accept::generated(&f.repo, &theme, &dir, "target/pipeline/parchment/sheet.svg", &[1, 2], &f.pack, &crate::records::approval("owner"))
            .unwrap();
    assert_eq!(accepted.receipts.len(), 2);
    // The pack W1's follow-up builds: pack.toml and symbols, no palette (that waits for #227).
    std::fs::remove_file(f.pack_file("palettes/parchment.toml")).unwrap();
    f.authored("pack.toml", "coordinator").unwrap();
    f.build().unwrap();
    let checked = f.check();
    assert!(checked.passed(), "{}", checked.lines().join("\n"));
    assert!(f.pack_file("symbols/conifer.1.toml").is_file() && f.pack_file("symbols/conifer.2.toml").is_file());
}

// ---- W2: settlements, landmarks, compass roses ----

/// W2's slots: settlements, landmarks and compass roses.
fn places(theme: &Theme) -> Vec<&generators::Slot> {
    theme.slots.iter().filter(|s| !wayside(s) && !vale(s)).filter(|s| !(s.id.starts_with("terrain.") || s.id.starts_with("tree."))).collect()
}

/// The one expected digest of Parchment's places, every W2 slot at its own seeds (settlements and
/// landmarks 1 to 4, compass roses 1 and 2): BLAKE3 of their files, in order (E1, as above).
const EXPECTED_PLACES: &str = "89479c4ca0df903263d3d000a71aa7d0adeb15fe14c08c0f2788908d5ec6fd0b";

#[test]
fn the_parchment_places_match_the_one_expected_digest() {
    let theme = parchment();
    let mut bytes = Vec::new();
    for slot in places(&theme) {
        for c in generators::generate(&theme, Some(&slot.id), &theme.seeds_of(slot)).unwrap() {
            bytes.extend(c.to_bytes().unwrap());
        }
    }
    let digest: String = blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPECTED_PLACES, "Parchment's places' bytes changed: on another target, or without a new VERSION");
}

/// The area of every fill of `role` and `kind`, in map units squared times 1024² (a box drawn at
/// its map size).
fn map_area(symbol: &Symbol, role: Role, kind: PartKind) -> i128 {
    let scale = i128::from(symbol.size().x / symbol.info().default_size);
    region(symbol, role, kind).twice_area() / (scale * scale)
}

/// The anchor sheet's seeds of `slot`.
fn shipped(theme: &Theme, slot: &str) -> Vec<Candidate> {
    let s = theme.slot(slot).unwrap();
    generators::generate(theme, Some(slot), &theme.seeds_of(s)).unwrap()
}

/// N53 for the places: every landmark's and settlement's shade is a face inside its body, on the
/// side away from the light (a lit body on its left: a tower's round side, each column's, the
/// anchor's right half, a house's wall past its corner). (A compass rose follows its own
/// convention: see the next test.)
#[test]
fn every_place_is_shaded_away_from_the_light() {
    let theme = parchment();
    for slot in
        ["landmark.castle", "landmark.tower", "landmark.ruin", "landmark.temple", "landmark.port", "settlement.hamlet", "settlement.town", "settlement.walled"]
    {
        for c in drawn(&theme, slot, 1..=12) {
            let (body, shade) = (body(&c.symbol), region(&c.symbol, Role::Shade, PartKind::Shade));
            let name = format!("{slot} seed {}", c.seed.0);
            assert!(!shade.is_empty(), "{name}: no shade");
            let past = op(&shade, &body, BoolOp::Difference).twice_area();
            assert!(past * 1000 <= shade.twice_area(), "{name}: the shade reaches past the body");
            // Each face is the shaded side of a lit body: just left of it, beside it, some of
            // the body is lit. (Slivers of a piece mostly hidden behind another, under a twentieth
            // of the shade, are left out.)
            let lit = op(&body, &shade, BoolOp::Difference);
            for face in shade.polygons().iter().filter(|f| MultiPolygon::new([(*f).clone()]).twice_area() * 20 >= shade.twice_area()) {
                let b = face.outer().bounds();
                let beside = rect(GridPoint::new(b.min().x - 128, b.min().y), GridPoint::new(b.min().x, b.max().y)).unwrap();
                assert!(!op(&lit, &beside, BoolOp::Intersection).is_empty(), "{name}: a face of shade has no lit body on its left");
            }
        }
    }
}

/// Settlements grow: on the anchor sheet every village's roofs cover more of the map than every
/// hamlet's, every town's than every village's, every city's than every town's. A walled town's
/// wall runs unbroken across its front: just above the base its walls and towers cover the
/// footprint from end to end, where an unwalled town's or city's houses leave gaps.
#[test]
fn settlements_grow_from_hamlet_to_walled_town() {
    let theme = parchment();
    let roofs = |slot: &str| -> Vec<i128> { shipped(&theme, slot).iter().map(|c| map_area(&c.symbol, Role::Settlement, PartKind::Fill)).collect() };
    let sizes = ["settlement.hamlet", "settlement.village", "settlement.town", "settlement.city"].map(roofs);
    for pair in sizes.windows(2) {
        let (smaller, larger) = (&pair[0], &pair[1]);
        assert!(smaller.iter().max() < larger.iter().min(), "a larger settlement's roofs cover no more than a smaller one's: {smaller:?} then {larger:?}");
    }
    // The share (per mille) of the footprint's width that the bodies cover just above the base.
    let front = |c: &Candidate| {
        let foot = c.symbol.footprint().outer().bounds();
        let y = c.symbol.anchor().y;
        let strip = rect(GridPoint::new(foot.min().x, y - 300), GridPoint::new(foot.max().x, y - 200)).unwrap();
        let covered = op(&body(&c.symbol), &strip, BoolOp::Intersection).twice_area();
        covered * 1000 / strip.twice_area()
    };
    let walled: Vec<i128> = shipped(&theme, "settlement.walled").iter().map(front).collect();
    let open: Vec<i128> = shipped(&theme, "settlement.town").iter().chain(&shipped(&theme, "settlement.city")).map(front).collect();
    assert!(walled.iter().all(|&w| w >= 800), "a walled town's front is broken: {walled:?}");
    assert!(open.iter().all(|&o| o < 800), "an unwalled town's front is unbroken: {open:?}");
}

/// N56 for the landmarks and roses: now and then a variant breaks its slot's pattern: some towers
/// wear a roof and some battlements; some castles have a keep behind the wall (three bodies'
/// worth of roofs or merlons, seen as a taller middle) and some not; some plain roses have a ring
/// and some none.
#[test]
fn now_and_then_a_place_breaks_its_pattern() {
    let theme = parchment();
    let roofed: Vec<bool> = drawn(&theme, "landmark.tower", 1..=24).iter().map(|c| !region(&c.symbol, Role::Settlement, PartKind::Fill).is_empty()).collect();
    assert!(roofed.contains(&true) && roofed.contains(&false), "towers: all roofed or none: {roofed:?}");
    // A castle with a keep: its highest point stands nearer the middle than either corner tower.
    let keep: Vec<bool> = drawn(&theme, "landmark.castle", 1..=24)
        .iter()
        .map(|c| {
            let body = body(&c.symbol);
            let top = body.rings().flat_map(|r| r.points().iter().copied()).min_by_key(|p| (p.y, p.x)).unwrap();
            let b = body.bounds().unwrap();
            let third = (b.max().x - b.min().x) / 4;
            top.x > b.min().x + third && top.x < b.max().x - third
        })
        .collect();
    assert!(keep.contains(&true) && keep.contains(&false), "castles: all with a keep or none: {keep:?}");
    // A ring crosses the ray a sixteenth of a turn east of north, between the points, from past
    // their reach there (0.34 of the half-width) to three fifths of the way out.
    let ringed: Vec<bool> = drawn(&theme, "ornament.compass.plain", 1..=24)
        .iter()
        .map(|c| {
            let half = c.symbol.size().x / 2;
            let (dx, dy) = (383, -924); // (sin, -cos) of a sixteenth of a turn, per mille
            let at = |r: i64, side: i64| GridPoint::new(half + dx * r / 1000 - dy * side / 1000, half + dy * r / 1000 + dx * side / 1000);
            let (near, far) = (half * 17 / 50, half * 3 / 5);
            let ray = MultiPolygon::from_loops(
                &[[at(near, -40), at(far, -40), at(far, 40), at(near, 40)]],
                &fantasymapcraft_base::Limits::default(),
                &BooleanBudget::default(),
            )
            .unwrap();
            !op(&region(&c.symbol, Role::Ink, PartKind::Ink), &ray, BoolOp::Intersection).is_empty()
        })
        .collect();
    assert!(ringed.contains(&true) && ringed.contains(&false), "plain roses: all ringed or none: {ringed:?}");
}

/// The sheet stands every candidate beside the theme's chosen symbols (R4 W2), once each, both
/// drawn on the band's land, and those are the approved ones: each is drawn as the committed pack
/// holds it. A theme that names none (Market Town's) gets no such band: its sheet is byte for
/// byte the painted sheet as before.
#[test]
fn the_sheet_stands_places_beside_the_approved_terrain() {
    let theme = parchment();
    assert!(!theme.beside.is_empty());
    for (slot, seed) in &theme.beside {
        let c = drawn(&theme, slot, [*seed]).remove(0);
        let file = Repo::here().unwrap().root().join(format!("packs/world-parchment/symbols/{}.toml", c.symbol.id().as_str()));
        assert_eq!(std::fs::read(&file).unwrap(), c.to_bytes().unwrap(), "{slot} seed {seed} is not the approved symbol {}", file.display());
    }
    let entries: Vec<Entry> = ["settlement.hamlet", "landmark.port"]
        .iter()
        .flat_map(|s| drawn(&theme, s, 1..=2))
        .map(|c| Entry { source: c.file_name(), symbol: c.symbol })
        .collect();
    let built = sheet::build_for(&theme, &entries).unwrap();
    assert_eq!(built.beside.as_ref().unwrap().numbers, (1..=4).collect::<Vec<u32>>(), "every candidate stands beside the chosen symbols once");
    // What the band draws: the candidates' roofs (the hamlets', in the madder) and the chosen
    // symbols' crowns (the broadleaf's and the conifer's, in the forest green) lie on its land.
    let land = built.beside.as_ref().unwrap().land;
    let palette = theme.palette.as_ref().unwrap();
    let on_band = |role: Role| {
        let Some(fantasymapcraft_pack::Paint::Colour(colour)) = palette.paint(role) else { panic!("{role:?} is not a colour") };
        built
            .list
            .items()
            .iter()
            .filter(|i| {
                matches!(i, Item::Path { paint: Paint::Solid(c), geom, .. } if c == colour && geom.bounds().is_some_and(|b| {
                    land.min().x <= b.min().x && land.min().y <= b.min().y && b.max().x <= land.max().x && b.max().y <= land.max().y
                }))
            })
            .count()
    };
    assert!(on_band(Role::Settlement) >= 2, "the candidates are not drawn on the band");
    assert!(on_band(Role::Forest) >= 1, "the chosen symbols are not drawn on the band");
    let alone = sheet::build_painted(&entries, theme.palette.as_ref()).unwrap();
    assert!(alone.beside.is_none() && alone.area.max().y < built.area.max().y);
    // A theme naming none draws exactly as the painted sheet did before the band (Market Town:
    // Stone and Timber's sheet has its vignette since R4 B2).
    let town = generators::theme(&Repo::here().unwrap(), "market-town").unwrap();
    let props: Vec<Entry> = generators::generate(&town, Some(&town.slots[0].id), &[Seed(1), Seed(2)])
        .unwrap()
        .into_iter()
        .map(|c| Entry { source: c.file_name(), symbol: c.symbol })
        .collect();
    let plain = sheet::build_for(&town, &props).unwrap();
    assert!(plain.beside.is_none(), "a theme naming no symbols to stand beside got a band");
    assert!(
        sheet::svg(&plain).unwrap() == sheet::svg(&sheet::build_painted(&props, town.palette.as_ref()).unwrap()).unwrap(),
        "a theme naming no symbols to stand beside draws another sheet than before"
    );
}

/// A compass rose by convention, not by light (D143): every point's dark face is on its
/// clockwise side, so opposite points' dark faces lie diagonally across the middle and the dark
/// faces turned half round about the middle (the box's centre) lie on themselves (at least 400 per
/// mille, for the hand's jitter and the longer north point; a rose lit from the upper left gives
/// 5 to 92). And the points meet at one sharp middle, their sides running in along the diagonals
/// (N88). The same under light from the upper right.
#[test]
fn a_compass_rose_is_dark_on_each_points_clockwise_side() {
    let theme = parchment();
    let turned = |c: &Candidate| {
        let dark = region(&c.symbol, Role::Ink, PartKind::Shade);
        let s = c.symbol.size();
        let loops: Vec<Vec<GridPoint>> = dark.rings().map(|r| r.points().iter().map(|p| GridPoint::new(s.x - p.x, s.y - p.y)).collect()).collect();
        let half_round = MultiPolygon::from_loops(&loops, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap();
        let union = op(&dark, &half_round, BoolOp::Union).twice_area();
        op(&dark, &half_round, BoolOp::Intersection).twice_area() * 1000 / union
    };
    // Each cardinal point, a third of the way out, is dark just clockwise of its axis and not just
    // anticlockwise of it: north dark on its east, east on its south, south on its west, west on
    // its north.
    let clockwise = |c: &Candidate| {
        let dark = region(&c.symbol, Role::Ink, PartKind::Shade);
        let half = c.symbol.size().x / 2;
        let (out, aside) = (half * 3 / 10, half / 50);
        [(0, -1), (1, 0), (0, 1), (-1, 0)].iter().all(|&(ux, uy)| {
            let on = |side: i64| GridPoint::new(half + ux * out - uy * aside * side, half + uy * out + ux * aside * side);
            covers(&dark, on(1)) && !covers(&dark, on(-1))
        })
    };
    // The points meet at one sharp middle (N88): each cardinal point's sides run in along the
    // diagonals, so just beside a diagonal, close to the middle, its anticlockwise side lies in the
    // dark face of the cardinal point before it and its clockwise side in the light face of the one
    // after (north-east: north's dark east, east's light north), not in one point's flat foot.
    let sharp_middle = |c: &Candidate| {
        // The light faces: the paper's, and north's in the madder on an ornate rose.
        let light = op(&region(&c.symbol, Role::Paper, PartKind::Fill), &region(&c.symbol, Role::Settlement, PartKind::Fill), BoolOp::Union);
        let dark = region(&c.symbol, Role::Ink, PartKind::Shade);
        let half = c.symbol.size().x / 2;
        let (out, aside) = (half / 50, half / 160);
        [(1, -1), (1, 1), (-1, 1), (-1, -1)].iter().all(|&(dx, dy)| {
            // Along the diagonal, then aside to its anticlockwise (+1) or clockwise (-1) side.
            let on = |side: i64| GridPoint::new(half + dx * out + dy * aside * side, half + dy * out - dx * aside * side);
            covers(&dark, on(1)) && covers(&light, on(-1))
        })
    };
    for slot in ["ornament.compass.plain", "ornament.compass.ornate"] {
        let mut params = theme.slot(slot).unwrap().params().unwrap();
        let mut roses = drawn(&theme, slot, 1..=4);
        params.get_mut("hand").and_then(|h| h.as_table_mut()).unwrap().insert("light".into(), toml::Value::Array(vec![1.0.into(), (-1.0).into()]));
        for seed in 1..=4 {
            let symbol = generators::ink::GENERATORS.iter().find(|g| g.id == "ink.compass").unwrap().run(&params, Seed(seed)).unwrap();
            roses.push(Candidate { slot: slot.into(), generator: "ink.compass", version: 1, seed: Seed(seed), symbol });
        }
        for c in &roses {
            assert!(sharp_middle(c), "{slot} seed {}: the points do not meet at a sharp middle along the diagonals", c.seed.0);
            let iou = turned(c);
            assert!(iou >= 400, "{slot} seed {}: the dark faces turned half round do not lie on themselves ({iou} per mille)", c.seed.0);
            assert!(clockwise(c), "{slot} seed {}: the dark faces are not on the points' clockwise sides", c.seed.0);
        }
    }
}

/// The one expected digest of Parchment's waysides (`ink.wayside`), every slot but D274's at its own seeds (E1, as above).
const EXPECTED_WAYSIDE: &str = "437439760e373293e0602268492a21d1f219b3a7090f402852588064a19e3bf1";

#[test]
fn the_parchment_waysides_match_the_one_expected_digest() {
    let theme = parchment();
    let mut bytes = Vec::new();
    for slot in theme.slots.iter().filter(|s| wayside(s) && !alternative(s)) {
        for c in generators::generate(&theme, Some(&slot.id), &theme.seeds_of(slot)).unwrap() {
            bytes.extend(c.to_bytes().unwrap());
        }
    }
    let digest: String = blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPECTED_WAYSIDE, "Parchment's waysides' bytes changed: on another target, or without a new VERSION");
}

/// The one expected digest of D274's drawings, each slot at its own seeds (E1, as above).
const EXPECTED_ALTERNATIVES: &str = "0fb9f979f681707f36dda0033acb5155a38ae1f44a1fb92924ad2f0cdc505680";

#[test]
fn the_parchment_alternatives_match_the_one_expected_digest() {
    let theme = parchment();
    let mut bytes = Vec::new();
    for slot in theme.slots.iter().filter(|s| alternative(s)) {
        for c in generators::generate(&theme, Some(&slot.id), &theme.seeds_of(slot)).unwrap() {
            bytes.extend(c.to_bytes().unwrap());
        }
    }
    let digest: String = blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPECTED_ALTERNATIVES, "Parchment's alternatives' bytes changed: on another target, or without a new VERSION");
}

/// A low mountain is broad: at least two and a half times as wide as it is high, and wider for its height than any lone
/// peak; its shade falls in several faces, one to a ridge.
#[test]
fn a_low_mountain_is_broad_and_shaded_ridge_by_ridge() {
    let theme = parchment();
    // The body's width per mille of its height.
    let broad = |c: &Candidate| {
        let b = region(&c.symbol, Role::Ground, PartKind::Fill).bounds().unwrap();
        (b.max().x - b.min().x) * 1000 / (b.max().y - b.min().y)
    };
    let widest_peak = drawn(&theme, "terrain.mountain", 1..=24).iter().map(broad).max().unwrap();
    for c in drawn(&theme, "terrain.mountain.low", 1..=24) {
        assert!(broad(&c) >= 2500 && broad(&c) > widest_peak, "seed {}: {} per mille of its height", c.seed.0, broad(&c));
        let faces = region(&c.symbol, Role::Shade, PartKind::Shade).polygons().len();
        assert!(faces > 1, "seed {}: one face in shade", c.seed.0);
    }
}

/// A mill, a bridge, a cave and standing stones are shaded on the side away from the light, inside their bodies; an arrow
/// points right, its barbs at that end (the map turns it to a way's).
#[test]
fn waysides_are_shaded_away_from_the_light_and_the_arrow_points_right() {
    let theme = parchment();
    for slot in ["landmark.windmill", "landmark.cave", "landmark.stones", "landmark.bridge"] {
        for c in drawn(&theme, slot, 1..=16) {
            let name = format!("{slot} seed {}", c.seed.0);
            let fills = [body(&c.symbol), region(&c.symbol, Role::Settlement, PartKind::Fill)];
            let shade = region(&c.symbol, Role::Shade, PartKind::Shade);
            let body = op(&fills[0], &fills[1], BoolOp::Union);
            assert!(!shade.is_empty(), "{name}: no shade");
            // An arch's shade lies in its opening, on its right: that side is held by the arches' own shape.
            if slot == "landmark.bridge" {
                continue;
            }
            assert!(op(&shade, &body, BoolOp::Difference).twice_area() * 1000 <= shade.twice_area(), "{name}: the shade reaches past the body");
            // A ring's stones are each shaded on their own right, which no one middle divides.
            if slot != "landmark.stones" {
                let b = body.bounds().unwrap();
                let mid = (b.min().x + b.max().x) / 2;
                assert!(covered(&shade, &body, mid, true) > covered(&shade, &body, mid, false), "{name}: the shade is not on the side away from the light");
            }
        }
    }
    for c in drawn(&theme, "ornament.arrow", 1..=16) {
        let ink = region(&c.symbol, Role::Ink, PartKind::Ink);
        let b = ink.bounds().unwrap();
        let tall = |x0: i64, x1: i64| {
            let slice = op(&ink, &rect(GridPoint::new(x0, b.min().y - 1), GridPoint::new(x1, b.max().y + 1)).unwrap(), BoolOp::Intersection);
            slice.bounds().map_or(0, |s| s.max().y - s.min().y)
        };
        let mid = (b.min().x + b.max().x) / 2;
        assert!(tall(mid, b.max().x + 1) > 2 * tall(b.min().x - 1, mid), "seed {}: the barbs are not at the right", c.seed.0);
    }
}
