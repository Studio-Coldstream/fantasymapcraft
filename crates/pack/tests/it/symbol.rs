//! Baked symbols: grid geometry read only in canonical form, inside its box, standing on a
//! footprint that holds the anchor, within budgets counted before anything is built.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Geometry, ItemId, Mode, PackError, PackLimits, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart, View, read_symbol};

use crate::{HILL, edit};

fn read(bytes: &[u8]) -> Result<Symbol, PackError> {
    read_symbol(bytes, &PackLimits::default())
}

/// `Ok` when `bytes` are refused with a message containing `why`.
fn refused(bytes: &[u8], why: &str) -> bool {
    match read(bytes) {
        Err(PackError::Parse { detail, .. }) => detail.contains(why),
        Err(PackError::Symbol { rule, .. }) => rule.to_string().contains(why),
        _ => false,
    }
}

/// The head of a symbol file written by hand: a World symbol in a box `size` quanta square,
/// anchored at the origin on a footprint triangle at the box's corner.
pub fn head(size: i64) -> String {
    format!(
        "id = \"x\"\nmode = \"world\"\nslot = \"terrain.x\"\nweight = 1\nview = \"oblique\"\nsize = [{size}, {size}]\nanchor = [0, 0]\ndefault_size = 1024\nfootprint = {{ outer = [[0, 0], [8, 8], [8, 0]] }}\n"
    )
}

/// What a World symbol built in code is for.
pub fn info(id: &str) -> SymbolInfo {
    SymbolInfo {
        id: ItemId::new(id).unwrap(),
        mode: Mode::World,
        slot: SlotId::new("terrain.x").unwrap(),
        variant_group: None,
        weight: 1,
        view: View::Oblique,
        default_size: 1024,
    }
}

/// `geometry` as a part that paints the ground.
pub fn ground(geometry: Geometry) -> SymbolPart {
    SymbolPart { role: Role::Ground, kind: PartKind::Fill, geometry }
}

fn ring(points: &[(i64, i64)]) -> Ring {
    Ring::new(points.iter().map(|&(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap()
}

const FILL: &str = "[[1024, 11264], [15360, 11264], [12288, 4096], [8192, 1024], [4096, 4096]]";

#[test]
fn the_hill_is_a_fill_and_two_lines_inside_its_box() {
    let hill = read(HILL).unwrap();
    let size = hill.size();
    let inside = |p: &GridPoint| (0..=size.x).contains(&p.x) && (0..=size.y).contains(&p.y);
    let (mut fills, mut lines) = (0, 0);
    for part in hill.parts() {
        match &part.geometry {
            Geometry::Fill(region) => {
                fills += 1;
                assert!(region.rings().flat_map(Ring::points).all(inside));
            }
            Geometry::Line(line) => {
                lines += 1;
                assert!(!line.closed() && line.points().iter().all(inside));
            }
        }
    }
    assert_eq!((fills, lines), (1, 2));
    assert!(inside(&hill.anchor()));
}

/// The same region written any way but geom's canonical form is refused, not repaired, so a
/// symbol's stored form is unique.
#[test]
fn fills_are_read_only_in_canonical_form() {
    let variants = [
        // Another start vertex, the other winding, a straight-through point, a closing repeat.
        "[[15360, 11264], [12288, 4096], [8192, 1024], [4096, 4096], [1024, 11264]]",
        "[[1024, 11264], [4096, 4096], [8192, 1024], [12288, 4096], [15360, 11264]]",
        "[[1024, 11264], [8192, 11264], [15360, 11264], [12288, 4096], [8192, 1024], [4096, 4096]]",
        "[[1024, 11264], [15360, 11264], [12288, 4096], [8192, 1024], [4096, 4096], [1024, 11264]]",
    ];
    for v in variants {
        assert!(refused(&edit(HILL, &format!("outer = {FILL}"), &format!("outer = {v}")), "canonical"), "{v}");
    }
    // What the reader accepts writes back to the same symbol.
    let hill = read(HILL).unwrap();
    assert_eq!(read(toml::to_string(&hill).unwrap().as_bytes()).unwrap(), hill);
}

#[test]
fn lines_have_no_repeated_points() {
    let line = "points = [[6144, 8192], [8192, 5120], [10240, 8192]]";
    assert!(refused(&edit(HILL, line, "points = [[6144, 8192], [6144, 8192], [10240, 8192]]"), "canonical"));
    assert!(refused(&edit(HILL, line, "points = [[6144, 8192], [8192, 5120], [6144, 8192]], closed = true"), "canonical"));
    assert!(read(&edit(HILL, line, "points = [[6144, 8192], [8192, 5120], [10240, 8192]], closed = true")).is_ok());
    assert!(read(&edit(HILL, line, "points = [[6144, 8192]]")).is_err());
}

#[test]
fn every_point_and_the_anchor_lie_in_the_box() {
    assert!(refused(&edit(HILL, "[15360, 11264]] }", "[16385, 11264]] }"), "outside its box"));
    assert!(refused(&edit(HILL, "anchor = [8192, 11264]", "anchor = [8192, -1]"), "outside its box"));
    assert!(refused(&edit(HILL, "size = [16384, 12288]", "size = [16384, 0]"), "symbol.size"));
    assert!(refused(&edit(HILL, "size = [16384, 12288]", "size = [16384, 4194305]"), "symbol.size"));

    let tri = ring(&[(0, 0), (64, 0), (64, 64)]);
    let part = || vec![ground(Geometry::Fill(MultiPolygon::new([Polygon::new(tri.clone(), [])])))];
    let foot = || Polygon::new(tri.clone(), []);
    let new = |size: i64, parts| Symbol::new(info("tri"), GridPoint::new(size, 64), GridPoint::new(0, 0), foot(), parts);
    assert!(new(64, part()).is_ok());
    assert_eq!(new(63, part()), Err(PackError::OutsideSymbol));
    assert!(new(64, vec![ground(Geometry::Fill(MultiPolygon::empty()))]).is_err());
    assert!(new(64, vec![]).is_err());
}

/// The point total is counted on the numbers as read, before any ring or line is built: two
/// lines, each under the per-list cap but over the total together, are refused for the total
/// though both repeat points (which building them would refuse).
#[test]
fn budgets_are_counted_before_building() {
    let half = vec!["[1, 1]"; 40_000].join(", ");
    let part = format!("[[parts]]\nrole = \"ink\"\nkind = \"ink\"\nline = {{ points = [{half}] }}\n");
    let text = format!("{}{part}{part}", head(8));
    assert!(refused(text.as_bytes(), "symbol points"));

    let mut many = head(8);
    for _ in 0..1024 {
        many += "[[parts]]\nrole = \"ink\"\nkind = \"ink\"\nline = { points = [[0, 0], [1, 1]] }\n";
    }
    assert!(read(many.as_bytes()).is_ok());
    // The part past the cap is refused as one too many before its (bad) content is read.
    many += "[[parts]]\nrole = \"ink\"\nkind = \"ink\"\nline = { points = \"not points\" }\n";
    assert!(refused(many.as_bytes(), "more than 1024"));
}

/// A triangle 8 quanta wide at cell `i` of a 64-wide grid of 16-quanta cells, offset by `at`.
fn triangle(i: i64, at: i64) -> Ring {
    let (x, y) = (at + (i % 64) * 16, at + (i / 64) * 16);
    Ring::new([(x, y), (x + 8, y), (x + 8, y + 8)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap()
}

/// `region` as a symbol file, written by hand (so it can say what `Symbol::new` refuses).
fn symbol_file(region: &MultiPolygon) -> String {
    let ring = |r: &Ring| format!("[{}]", r.points().iter().map(|p| format!("[{}, {}]", p.x, p.y)).collect::<Vec<_>>().join(", "));
    let polygons: Vec<String> = region
        .polygons()
        .iter()
        .map(|p| format!("{{ outer = {}, holes = [{}] }}", ring(p.outer()), p.holes().iter().map(ring).collect::<Vec<_>>().join(", ")))
        .collect();
    format!("{}[[parts]]\nrole = \"ground\"\nkind = \"fill\"\nfill = [{}]\n", head(2048), polygons.join(", "))
}

/// Building a symbol in code and reading one apply the same caps: at a cap both accept (and what
/// is built reads back equal), one past it both refuse. Polygons per fill and holes per polygon.
#[test]
fn building_and_reading_share_the_ring_caps() {
    let corner = GridPoint::new(0, 0);
    let foot = Polygon::new(ring(&[(0, 0), (8, 8), (8, 0)]), []);
    let size = GridPoint::new(2048, 2048);
    let polygons = |n: i64| MultiPolygon::new((0..n).map(|i| Polygon::new(triangle(i, 0), [])));
    let outer = Ring::new([(0, 0), (2048, 0), (2048, 2048), (0, 2048)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let holes = |n: i64| MultiPolygon::new([Polygon::new(outer.clone(), (0..n).map(|i| triangle(i, 4)))]);

    for region in [&polygons as &dyn Fn(i64) -> MultiPolygon, &holes] {
        let at_cap = region(1024);
        let built = Symbol::new(info("x"), size, corner, foot.clone(), vec![ground(Geometry::Fill(at_cap.clone()))]).unwrap();
        assert_eq!(read(toml::to_string(&built).unwrap().as_bytes()).unwrap(), built);
        assert_eq!(read(symbol_file(&at_cap).as_bytes()).unwrap(), built);

        let over = region(1025);
        assert!(matches!(Symbol::new(info("x"), size, corner, foot.clone(), vec![ground(Geometry::Fill(over.clone()))]), Err(PackError::TooMany { .. })));
        assert!(refused(symbol_file(&over).as_bytes(), "more than 1024"));
    }
}

/// The anchor, the point placed on the map, lies in the footprint the symbol stands on: on its
/// boundary or inside, never in a hole or beside it, whether the symbol is read or built.
#[test]
fn the_anchor_lies_in_the_footprint() {
    let hill = read(HILL).unwrap();
    let foot = "footprint = { outer = [[1024, 10240], [1024, 12288], [15360, 12288], [15360, 10240]] }";
    let anchored = |x: i64, y: i64| edit(HILL, "anchor = [8192, 11264]", &format!("anchor = [{x}, {y}]"));
    // Inside, on an edge, at a corner: accepted.
    for (x, y) in [(8192, 11264), (8192, 10240), (1024, 12288), (15360, 11000)] {
        assert!(read(&anchored(x, y)).is_ok(), "({x}, {y})");
    }
    // In the box but beside the footprint: refused.
    for (x, y) in [(8192, 10239), (1023, 11264), (15361, 11264), (0, 0)] {
        assert!(refused(&anchored(x, y), "outside its footprint"), "({x}, {y})");
    }
    // In a hole of the footprint: refused; the same footprint with the anchor off the hole reads.
    let holed = format!("{foot}\n").replace(" }\n", ", holes = [[[7168, 10752], [9216, 10752], [9216, 11776], [7168, 11776]]] }\n");
    let with_hole = edit(HILL, &format!("{foot}\n"), &holed);
    assert!(refused(&with_hole, "outside its footprint"));
    assert!(read(&edit(&with_hole, "anchor = [8192, 11264]", "anchor = [4096, 11264]")).is_ok());
    // A footprint reaching outside the box is refused.
    assert!(refused(&edit(HILL, "[15360, 12288], [15360, 10240]", "[16385, 12288], [16385, 10240]"), "outside its box"));

    // Built in code, the same rule.
    let parts = hill.parts().to_vec();
    let at = |x: i64, y: i64| Symbol::new(hill.info().clone(), hill.size(), GridPoint::new(x, y), hill.footprint().clone(), parts.clone());
    assert!(at(8192, 10240).is_ok());
    assert_eq!(at(8192, 10239), Err(PackError::AnchorOutsideFootprint));
}

/// Typed read refusals retain the same entry and displayed diagnostic as parse refusals.
#[test]
fn read_rules_retain_their_type_and_location() {
    for (bytes, expected) in [
        (edit(HILL, "anchor = [8192, 11264]", "anchor = [8192, 10239]"), PackError::AnchorOutsideFootprint),
        (edit(HILL, "anchor = [8192, 11264]", "anchor = [8192, -1]"), PackError::OutsideSymbol),
        (edit(HILL, "size = [16384, 12288]", "size = [8000, 12288]"), PackError::OutsideSymbol),
    ] {
        let error = read(&bytes).unwrap_err();
        let previous = PackError::Parse { entry: "symbol".into(), detail: expected.to_string() };
        assert_eq!(error.to_string(), previous.to_string());
        assert!(matches!(error, PackError::Symbol { entry, rule } if entry == "symbol" && *rule == expected));
        let files = crate::files();
        let changed = crate::with(&files, "symbols/hill.toml", &bytes);
        let error = crate::load(&changed).unwrap_err();
        assert!(matches!(error, PackError::Symbol { entry, rule } if entry == "symbols/hill.toml" && *rule == expected));
    }
}
