//! `packtool check` (R4 plan E6: variants are a family, not copies): the reference candidates keep
//! every relation, and each relation has a fixture that breaks it, and only it.

use fantasymapcraft_base::{Limits, Seed};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring, Winding};
use fantasymapcraft_pack::{Geometry, ItemId, Line, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart};
use packtool::check::{self, Input, Relation, Report, Rules};
use packtool::generators::{self, Candidate, REFERENCE, kit};
use packtool::out::Out;

fn hills(seeds: impl IntoIterator<Item = u64>) -> Vec<Candidate> {
    let seeds: Vec<Seed> = seeds.into_iter().map(Seed).collect();
    generators::generate(&REFERENCE, None, &seeds).unwrap()
}

fn input(c: &Candidate) -> Input {
    Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() }
}

fn inputs(seeds: impl IntoIterator<Item = u64>) -> Vec<Input> {
    hills(seeds).iter().map(input).collect()
}

/// `symbol` as a candidate file named `source`.
fn file(source: &str, symbol: Symbol) -> Input {
    let c = Candidate { slot: "terrain.hill".into(), generator: "fixture", version: 1, seed: Seed(0), symbol };
    Input { source: source.to_owned(), bytes: c.to_bytes().unwrap() }
}

/// `symbol` with other parts, or another footprint.
fn with(symbol: &Symbol, footprint: Option<Polygon>, parts: Vec<SymbolPart>) -> Symbol {
    with_info(symbol, symbol.info().clone(), footprint, parts)
}

/// `symbol` with another id or variant group as well.
fn with_info(symbol: &Symbol, info: SymbolInfo, footprint: Option<Polygon>, parts: Vec<SymbolPart>) -> Symbol {
    Symbol::new(info, symbol.size(), symbol.anchor(), footprint.unwrap_or_else(|| symbol.footprint().clone()), parts).unwrap()
}

fn polygon(loop_: [GridPoint; 4]) -> Polygon {
    Polygon::new(Ring::new(loop_, &Limits::default()).unwrap().with_winding(Winding::CounterClockwise), [])
}

/// `bytes` as a TOML table, changed by `edit`, written back.
fn edited(bytes: &[u8], edit: impl FnOnce(&mut toml::Table)) -> Vec<u8> {
    let mut table: toml::Table = std::str::from_utf8(bytes).unwrap().parse().unwrap();
    edit(&mut table);
    toml::to_string(&table).unwrap().into_bytes()
}

fn pair(x: i64, y: i64) -> toml::Value {
    toml::Value::Array(vec![toml::Value::Integer(x), toml::Value::Integer(y)])
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> [GridPoint; 4] {
    [GridPoint::new(x0, y0), GridPoint::new(x0, y1), GridPoint::new(x1, y1), GridPoint::new(x1, y0)]
}

fn region(loops: &[[GridPoint; 4]]) -> MultiPolygon {
    MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default()).unwrap()
}

fn run(inputs: &[Input]) -> Report {
    check::check(inputs, &Rules::default())
}

/// Every finding is of `relation` and names `source`; and there is one.
fn only(report: &Report, relation: Relation, source: &str) {
    assert!(report.fails(relation, source), "{source} keeps \"{}\": {:#?}", relation.name(), report.lines());
    for f in &report.findings {
        assert!(f.relation == relation && f.sources.iter().any(|s| s == source), "an unrelated finding: {f:?}");
    }
}

#[test]
fn the_reference_candidates_keep_every_relation() {
    let report = run(&inputs(1..=12));
    assert!(report.passed(), "{:#?}", report.lines());
    let slot = &report.slots[0];
    assert_eq!(slot.variants, 12);
    let (lo, hi) = slot.overlap.unwrap();
    let rules = Rules::default();
    assert!(rules.family_floor <= lo && hi < rules.copy_ceiling, "the overlaps lie between the floor and the ceiling");
}

#[test]
fn identical_variants_are_copies() {
    let mut set = inputs(1..=4);
    let copy = Input { source: "terrain.hill/copy-of-1.toml".into(), bytes: set[0].bytes.clone() };
    set.push(copy);
    let report = run(&set);
    only(&report, Relation::Distinct, "terrain.hill/copy-of-1.toml");
    assert!(report.findings.iter().all(|f| f.sources.contains(&set[0].source)), "the copy is paired with its original");
}

#[test]
fn a_variant_whose_art_reaches_past_its_footprint_is_found() {
    let hill = hills([5]).remove(0).symbol;
    // A footprint a tenth of the hill's width, round its anchor: the art overhangs it on both sides.
    let a = hill.anchor();
    let narrow =
        Polygon::new(Ring::new(rect(a.x - 512, a.y - 256, a.x + 512, a.y + 256), &Limits::default()).unwrap().with_winding(Winding::CounterClockwise), []);
    let mut set = inputs(1..=4);
    set.push(file("terrain.hill/narrow.toml", with(&hill, Some(narrow), hill.parts().to_vec())));
    only(&run(&set), Relation::WithinFootprint, "terrain.hill/narrow.toml");
}

#[test]
fn a_variant_cut_by_its_box_is_found() {
    let hill = hills([5]).remove(0).symbol;
    // A stroke from the top of the box down to the hill, above its anchor: inside the box and over
    // the footprint's width, but touching the box's top, as a drawing cut there would.
    let a = hill.anchor();
    let mut parts = hill.parts().to_vec();
    parts.push(SymbolPart { role: Role::Ink, kind: PartKind::Ink, geometry: Geometry::Fill(region(&[rect(a.x - 128, 0, a.x + 128, a.y)])) });
    let mut set = inputs(1..=4);
    set.push(file("terrain.hill/cut.toml", with(&hill, None, parts)));
    only(&run(&set), Relation::NotCut, "terrain.hill/cut.toml");
}

#[test]
fn an_anchor_outside_its_footprint_is_found() {
    let mut set = inputs(1..=4);
    // The box's top left corner: inside the box, far above the footprint along the base.
    let bytes = edited(&set[3].bytes, |t| {
        t.insert("anchor".into(), pair(0, 0));
    });
    set[3] = Input { source: "terrain.hill/anchor-in-the-sky.toml".into(), bytes };
    only(&run(&set), Relation::AnchorInFootprint, "terrain.hill/anchor-in-the-sky.toml");
}

#[test]
fn a_candidate_past_its_budget_is_found() {
    let hill = hills([6]).remove(0).symbol;
    let budget = Rules::default().budget;
    // Stipple over the whole box, far denser than art drawn a few map units wide needs: dots of
    // 64 quanta every 128, in parts of at most 1,000 dots, past the budget's points.
    let dots: Vec<[GridPoint; 4]> = (0..hill.size().y / 128)
        .flat_map(|j| (0..hill.size().x / 128).map(move |i| rect(i * 128 + 32, j * 128 + 32, i * 128 + 96, j * 128 + 96)))
        .take(usize::try_from(budget.points / 4 + 1000).unwrap())
        .collect();
    let mut parts = hill.parts().to_vec();
    for chunk in dots.chunks(1000) {
        parts.push(SymbolPart { role: Role::Ink, kind: PartKind::Shade, geometry: Geometry::Fill(region(chunk)) });
    }
    let mut set = inputs(1..=4);
    set.push(file("terrain.hill/too-dense.toml", with(&hill, None, parts)));
    only(&run(&set), Relation::Budget, "terrain.hill/too-dense.toml");
}

#[test]
fn a_stranger_in_a_slot_is_not_of_the_family() {
    let hill = hills([7]).remove(0).symbol;
    // A low slab along the footprint where the others are domes: same ground, another shape.
    let foot = hill.footprint().outer().bounds();
    let base = hill.anchor().y;
    let slab = region(&[rect(foot.min().x, base - 512, foot.max().x, base)]);
    let stranger = with(&hill, None, vec![SymbolPart { role: Role::Ground, kind: PartKind::Fill, geometry: Geometry::Fill(slab) }]);
    let mut set = inputs(1..=4);
    set.push(file("terrain.hill/slab.toml", stranger));
    let report = run(&set);
    only(&report, Relation::Family, "terrain.hill/slab.toml");
    assert_eq!(report.findings.len(), 4, "the slab is a stranger to each of the four hills");
}

/// Not the same bytes: another id, another seed's name, and every part moved a few quanta.
#[test]
fn a_near_copy_under_another_id_is_a_copy() {
    let mut set = inputs(1..=4);
    let hill = hills([1]).remove(0).symbol;
    let moved: Vec<SymbolPart> = hill
        .parts()
        .iter()
        .map(|part| {
            let Geometry::Fill(region) = &part.geometry else { unreachable!("the hill draws fills") };
            let loops: Vec<Vec<GridPoint>> = region.rings().map(|r| r.points().iter().map(|p| GridPoint::new(p.x + 6, p.y - 3)).collect()).collect();
            let region = MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap();
            SymbolPart { role: part.role, kind: part.kind, geometry: Geometry::Fill(region) }
        })
        .collect();
    let info = SymbolInfo { id: ItemId::new("hill.1001").unwrap(), ..hill.info().clone() };
    set.push(file("terrain.hill/reference.hill.v2.1001.toml", with_info(&hill, info, None, moved)));
    let report = run(&set);
    only(&report, Relation::Distinct, "terrain.hill/reference.hill.v2.1001.toml");
    assert!(report.findings.iter().all(|f| f.sources.contains(&set[0].source)), "the near copy is paired with its original");
}

#[test]
fn a_point_outside_the_box_is_found() {
    let mut set = inputs(1..=4);
    // A box half as wide: the hill's right half, its anchor and footprint lie past it.
    let bytes = edited(&set[2].bytes, |t| {
        t.insert("size".into(), pair(8000, 12288));
    });
    set[2] = Input { source: "terrain.hill/half-a-box.toml".into(), bytes };
    only(&run(&set), Relation::InsideBox, "terrain.hill/half-a-box.toml");
}

#[test]
fn a_candidate_outside_its_slots_folder_is_found() {
    let mut set = inputs(1..=5);
    set[4].source = "terrain.mountain/reference.hill.v2.5.toml".into();
    only(&run(&set), Relation::InItsSlot, "terrain.mountain/reference.hill.v2.5.toml");
}

#[test]
fn a_file_past_the_bytes_budget_is_not_read_further() {
    let mut set = inputs(1..=4);
    let budget = Rules::default().budget;
    let mut bytes = set[3].bytes.clone();
    bytes.extend(format!("# {}\n", "x".repeat(usize::try_from(budget.bytes).unwrap())).into_bytes());
    set[3] = Input { source: "terrain.hill/padded.toml".into(), bytes };
    only(&run(&set), Relation::Budget, "terrain.hill/padded.toml");
}

#[test]
fn a_candidate_with_too_many_parts_is_found() {
    let hill = hills([6]).remove(0).symbol;
    let budget = Rules::default().budget;
    // Small dots along the base, inside the dome, one part each: few points, many parts.
    let base = hill.anchor().y;
    let mut parts = hill.parts().to_vec();
    for i in 0..budget.parts as i64 {
        let x = hill.anchor().x - 2048 + i * 48;
        parts.push(SymbolPart { role: Role::Ink, kind: PartKind::Shade, geometry: Geometry::Fill(region(&[rect(x, base - 200, x + 32, base - 168)])) });
    }
    let mut set = inputs(1..=4);
    set.push(file("terrain.hill/many-parts.toml", with(&hill, None, parts)));
    only(&run(&set), Relation::Budget, "terrain.hill/many-parts.toml");
}

#[test]
fn art_hanging_below_its_footprint_is_found() {
    let hill = hills([8]).remove(0).symbol;
    // A root under the base, below the footprint's band by far more than an eighth of it.
    let (a, size) = (hill.anchor(), hill.size());
    let mut parts = hill.parts().to_vec();
    parts.push(SymbolPart { role: Role::Ink, kind: PartKind::Ink, geometry: Geometry::Fill(region(&[rect(a.x - 256, a.y, a.x + 256, size.y)])) });
    let mut set = inputs(1..=4);
    set.push(file("terrain.hill/rooted.toml", with(&hill, None, parts)));
    only(&run(&set), Relation::WithinFootprint, "terrain.hill/rooted.toml");
}

/// Seen from above, art past the top of the footprint is found; a hill's art above its
/// footprint (seen obliquely) is not (every other test's hills).
#[test]
fn top_down_art_above_its_footprint_is_found() {
    let roofs: Vec<Symbol> = (1..=4).map(|s| kit::roof(Seed(s)).unwrap()).collect();
    let mut set: Vec<Input> = roofs.iter().zip(1..).map(|(r, s)| file(&format!("kit.roof/roof.{s}.toml"), r.clone())).collect();
    let roof = &roofs[3];
    // The footprint loses its top two fifths; the anchor, in its middle, stays inside.
    let foot = roof.footprint().outer().bounds();
    let top = foot.min().y + (foot.max().y - foot.min().y) * 2 / 5;
    let cut = polygon(rect(foot.min().x, top, foot.max().x, foot.max().y));
    set[3] = file("kit.roof/roof-past-its-lot.toml", with(roof, Some(cut), roof.parts().to_vec()));
    assert!(run(&set[..3]).passed(), "the roofs themselves keep every relation");
    only(&run(&set), Relation::WithinFootprint, "kit.roof/roof-past-its-lot.toml");
}

#[test]
fn a_variant_without_filled_area_has_no_silhouette_to_compare() {
    let hill = hills([9]).remove(0).symbol;
    let (a, foot) = (hill.anchor(), hill.footprint().outer().bounds());
    let line = Line::new(vec![GridPoint::new(foot.min().x, a.y), GridPoint::new(a.x, a.y - 4096), GridPoint::new(foot.max().x, a.y)], false).unwrap();
    let outline = with(&hill, None, vec![SymbolPart { role: Role::Ink, kind: PartKind::Ink, geometry: Geometry::Line(line) }]);
    let mut set = inputs(1..=4);
    set.push(file("terrain.hill/outline-only.toml", outline));
    only(&run(&set), Relation::Distinct, "terrain.hill/outline-only.toml");
}

/// `hill`'s place filled by squares or strips instead: each given by its corner (across the footprint and up from the base)
/// and its size, in hundredths of the footprint's width; in the slot `slot`.
fn in_pieces(hill: &Symbol, slot: &str, pieces: &[[i64; 4]]) -> Symbol {
    let foot = hill.footprint().outer().bounds();
    let (x0, wide, base) = (foot.min().x, foot.max().x - foot.min().x, hill.anchor().y);
    let at = |x: i64, y: i64| (x0 + wide * x / 100, base - wide * y / 100);
    let loops: Vec<[GridPoint; 4]> = pieces
        .iter()
        .map(|&[x, y, w, h]| {
            let ((left, bottom), (right, top)) = (at(x, y), at(x + w, y + h));
            rect(left, top, right, bottom)
        })
        .collect();
    let info = SymbolInfo { slot: SlotId::new(slot).unwrap(), ..hill.info().clone() };
    with_info(hill, info, None, vec![SymbolPart { role: Role::Ground, kind: PartKind::Fill, geometry: Geometry::Fill(region(&loops)) }])
}

/// Loose houses (four huts) lie elsewhere in every variant: in a slot declared so they are one family when they fill the
/// same place, and a variant that fills another place, or one body among them, is a stranger still.
#[test]
fn things_lying_apart_are_one_family_by_the_place_they_fill() {
    const SLOT: &str = "settlement.hamlet.loose";
    let hill = hills([5]).remove(0).symbol;
    let huts = |name: &str, places: [[i64; 2]; 4]| file(&format!("{SLOT}/{name}.toml"), in_pieces(&hill, SLOT, &places.map(|[x, y]| [x, y, 8, 8])));
    let one = huts("huts.1", [[0, 0], [30, 20], [60, 4], [90, 22]]);
    let report = run(&[one.clone(), huts("huts.2", [[2, 18], [18, 2], [45, 20], [88, 3]])]);
    assert!(report.passed(), "{:#?}", report.lines());
    let corner = huts("corner", [[0, 0], [12, 0], [0, 12], [12, 12]]);
    only(&run(&[one.clone(), corner]), Relation::Family, &format!("{SLOT}/corner.toml"));
    let body = file(&format!("{SLOT}/body.toml"), in_pieces(&hill, SLOT, &[[0, 0, 98, 30]]));
    only(&run(&[one, body]), Relation::Family, &format!("{SLOT}/body.toml"));
}

/// Hills that have come to pieces, three strips lying down in one and standing up in the other, fill the same place but are
/// no hills: a slot that is not declared to be things lying apart is held to its shape.
#[test]
fn a_hill_in_pieces_is_not_taken_for_things_lying_apart() {
    let hill = hills([5]).remove(0).symbol;
    let lying = in_pieces(&hill, "terrain.hill", &[[0, 0, 96, 2], [0, 14, 96, 2], [0, 28, 96, 2]]);
    let standing = in_pieces(&hill, "terrain.hill", &[[0, 0, 2, 30], [47, 0, 2, 30], [94, 0, 2, 30]]);
    let set = [file("terrain.hill/lying.toml", lying), file("terrain.hill/standing.toml", standing)];
    only(&run(&set), Relation::Family, "terrain.hill/standing.toml");
}

/// The slab of the stranger test, in a variant group of its own, is not held to the hills'
/// shape: variants are compared within their group.
#[test]
fn variants_of_another_group_are_not_compared() {
    let hill = hills([7]).remove(0).symbol;
    let foot = hill.footprint().outer().bounds();
    let base = hill.anchor().y;
    let slab = region(&[rect(foot.min().x, base - 512, foot.max().x, base)]);
    let info = SymbolInfo { variant_group: Some(ItemId::new("slabs").unwrap()), ..hill.info().clone() };
    let slab = with_info(&hill, info, None, vec![SymbolPart { role: Role::Ground, kind: PartKind::Fill, geometry: Geometry::Fill(slab) }]);
    let mut set = inputs(1..=4);
    set.push(file("terrain.hill/slab.toml", slab));
    let report = run(&set);
    assert!(report.passed(), "{:#?}", report.lines());
    assert_eq!(report.slots.len(), 2, "the hills and the slab are compared as two groups");
}

/// On disk: what is not a candidate of one of the theme's slots is skipped and named, and a file
/// is read no further than the bytes budget and one byte, then found past it.
#[test]
fn read_names_what_it_skips_and_stops_just_past_the_budget() {
    let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("packtool-check-read-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let out = Out::new(&base, None).unwrap();
    generators::write(&out, &REFERENCE, &hills(1..=3)).unwrap();
    let dir = generators::candidates_dir(out.path(), &REFERENCE);
    std::fs::write(dir.join("loose.toml"), "x").unwrap();
    std::fs::write(dir.join("terrain.hill").join("notes.txt"), "x").unwrap();
    std::fs::create_dir_all(dir.join("terrain.other")).unwrap();
    std::fs::write(dir.join("terrain.other").join("stray.toml"), "x").unwrap();
    let budget = Rules::default().budget.bytes;
    let huge = vec![b'#'; usize::try_from(budget * 4).unwrap()];
    std::fs::write(dir.join("terrain.hill").join("reference.hill.v2.99.toml"), &huge).unwrap();

    let read = check::read(&dir, &[&*REFERENCE.slots[0].id], &Rules::default()).unwrap();
    for name in ["loose.toml", "terrain.hill/notes.txt", "terrain.other/stray.toml"] {
        assert!(read.skipped.iter().any(|s| s.starts_with(name)), "{name} is not named as skipped: {:?}", read.skipped);
    }
    assert_eq!(read.inputs.len(), 4, "the three hills and the huge file are read");
    let huge = read.inputs.iter().find(|i| i.source.ends_with(".99.toml")).unwrap();
    assert!(huge.bytes.len() as u64 <= budget + 1, "the huge file is read past the budget");
    only(&run(&read.inputs), Relation::Budget, &huge.source);
    std::fs::remove_dir_all(base).unwrap();
}
