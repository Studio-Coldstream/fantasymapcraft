//! The marker generator (D279): its candidates' bytes (E1), every relation of E6 on the seeds the owner approved (D280),
//! the grey on the side away from its light (the upper right), and wrong parameters refused.

use fantasymapcraft_base::blake3;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_pack::{Geometry, PartKind, Role, Symbol};
use packtool::check::{self, Input, Rules};
use packtool::generators::{self, Candidate, Params, Theme};
use packtool::hand::rect;
use packtool::policy::Repo;

const THEME: &str = include_str!("../../../themes/marker/theme.toml");

/// The one expected digest of the Marker theme's candidates, every slot at its own seeds: BLAKE3 of their files, in order
/// (E1; the gate runs it on every target). These are the drawings the owner approved, but for the eight walled
/// cities, whose filled ground is new in the theme file and not in the pack until it is approved: another digest is other drawings, with a new
/// `VERSION` or new numbers in the theme file, and a new sheet to approve.
const EXPECTED: &str = "c07ebcb4980b268e5db4b4242fc1b46c2240b30797993c0e66d20136b2577482";

fn marker() -> Theme {
    generators::theme(&Repo::here().unwrap(), "marker").unwrap()
}

fn drawn() -> &'static [Candidate] {
    static DRAWN: std::sync::OnceLock<Vec<Candidate>> = std::sync::OnceLock::new();
    DRAWN.get_or_init(|| generators::generate_default(&marker(), None).unwrap())
}

/// `symbol`'s part in `role` and `kind`.
fn part(symbol: &Symbol, role: Role, kind: PartKind) -> MultiPolygon {
    let mut fills = symbol.parts().iter().filter(|p| p.role == role && p.kind == kind);
    fills.find_map(|p| if let Geometry::Fill(r) = &p.geometry { Some(r.clone()) } else { None }).unwrap_or(MultiPolygon::empty())
}

/// `region` between `from` and `to` across.
fn slice(region: &MultiPolygon, from: i64, to: i64) -> MultiPolygon {
    let b = region.bounds().unwrap();
    let cut = rect(GridPoint::new(from, b.min().y - 1), GridPoint::new(to, b.max().y + 1)).unwrap();
    boolean(region, &cut, BoolOp::Intersection, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap()
}

#[test]
fn the_marker_symbols_match_the_one_expected_digest() {
    let mut bytes = Vec::new();
    for c in drawn() {
        bytes.extend(c.to_bytes().unwrap());
    }
    let digest: String = blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPECTED, "the marker symbols' bytes changed: on another target, or without a new VERSION");
}

#[test]
fn the_approved_seeds_keep_every_relation() {
    let input = |c: &Candidate| Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() };
    let report = check::check(&drawn().iter().map(input).collect::<Vec<_>>(), &Rules::default());
    assert!(report.passed(), "{:#?}", report.lines());
}

/// A walled city hides what is behind it: ink and filled ground together leave no hole that a road or a river would show through. But for the
/// ground, a drawing whose wall is as deep as usual is the one without its court.
#[test]
fn nothing_shows_inside_a_citys_wall() {
    let theme = marker();
    let seeds: Vec<_> = (1..=24).map(fantasymapcraft_base::Seed).collect();
    let holes = |s: &Symbol| {
        let (ink, ground) = (part(s, Role::Ink, PartKind::Ink), part(s, Role::Ground, PartKind::Fill));
        let both = boolean(&ink, &ground, BoolOp::Union, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap();
        both.polygons().iter().map(|p| p.holes().len()).sum::<usize>()
    };
    for slot in ["place.city", "settlement.walled"] {
        let mut open = theme.slot(slot).unwrap().clone();
        let Params::Given(table) = &mut open.params else { panic!("a theme file's slot") };
        let deep = table.remove("court").unwrap().as_array().unwrap().clone();
        let open = Theme { slots: std::borrow::Cow::Owned(vec![open]), ..theme.clone() };
        let was = generators::generate(&open, Some(slot), &seeds).unwrap();
        for (is, was) in generators::generate(&theme, Some(slot), &seeds).unwrap().iter().zip(&was) {
            let (is, was, seed) = (&is.symbol, &was.symbol, is.seed.0);
            assert_eq!(holes(is), 0, "{slot} seed {seed}");
            assert!(holes(was) > 0, "{slot} seed {seed}: it had none");
            let rest = |s: &Symbol| s.parts().iter().filter(|p| (p.role, p.kind) != (Role::Ground, PartKind::Fill)).cloned().collect::<Vec<_>>();
            let usual = deep[(seed as usize - 1) % deep.len()].as_float() == Some(1.0);
            assert_eq!(rest(is) == rest(was), usual, "{slot} seed {seed}");
        }
    }
}

/// The light comes from the upper right: a mountain's grey is left of its top and a hill's left of its middle; a range's
/// pieces rise and fall towards the middle of the range; an arrow points right.
#[test]
fn the_grey_lies_on_the_left_ranges_rise_and_fall_and_the_arrow_points_right() {
    let theme = marker();
    let seeds: Vec<_> = (1..=24).map(fantasymapcraft_base::Seed).collect();
    let of = |slot: &str| generators::generate(&theme, Some(slot), &seeds).unwrap();
    for slot in ["terrain.mountain", "terrain.hill"] {
        for c in of(slot) {
            let (ink, grey) = (part(&c.symbol, Role::Ink, PartKind::Ink), part(&c.symbol, Role::Shade, PartKind::Shade));
            let (b, g) = (ink.bounds().unwrap(), grey.bounds().unwrap());
            assert!(g.min().x + g.max().x < b.min().x + b.max().x, "{slot} seed {}: the grey is not on the left", c.seed.0);
        }
    }
    // How far up the page the ink of the left and the right third reaches (a smaller number is higher).
    let tops = |c: &Candidate| {
        let ink = part(&c.symbol, Role::Ink, PartKind::Ink);
        let b = ink.bounds().unwrap();
        let third = (b.max().x - b.min().x) / 3;
        [slice(&ink, b.min().x - 1, b.min().x + third), slice(&ink, b.max().x - third, b.max().x + 1)].map(|s| s.bounds().unwrap().min().y)
    };
    assert!(of("terrain.range.left").iter().map(tops).all(|[left, right]| right < left), "a left end does not rise to the right");
    assert!(of("terrain.range.right").iter().map(tops).all(|[left, right]| left < right), "a right end does not fall to the right");
    for c in of("ornament.arrow") {
        let ink = part(&c.symbol, Role::Ink, PartKind::Ink);
        let b = ink.bounds().unwrap();
        let mid = (b.min().x + b.max().x) / 2;
        let tall = |s: MultiPolygon| s.bounds().map_or(0, |s| s.max().y - s.min().y);
        assert!(tall(slice(&ink, mid, b.max().x + 1)) > 2 * tall(slice(&ink, b.min().x - 1, mid)), "seed {}: the barbs are not at the right", c.seed.0);
    }
}

#[test]
fn a_marker_theme_file_is_refused_at_once_for_a_wrong_parameter() {
    assert!(generators::from_file(THEME.as_bytes()).is_ok());
    let broken = [
        ("light from the upper left", THEME.replacen("light = [1.0, -1.0]", "light = [-1.0, -1.0]", 1)),
        ("a pen that tapers", THEME.replacen("taper = 0.0", "taper = 0.5", 1)),
        ("a mountain that could pass its box", THEME.replacen("width = [0.68, 0.88]", "width = [0.68, 0.97]", 1)),
        ("a mountain of no height", THEME.replacen("height = [0.62, 0.88]", "height = [0.0, 0.88]", 1)),
        ("a stem more often than always", THEME.replacen("stem = 0.3", "stem = 1.3", 1)),
        ("a wall round a town", THEME.replacen("kind = \"town\"", "kind = \"town\"\ncourt = [1.0]", 1)),
        ("a kind nobody draws", THEME.replacen("kind = \"cave\"", "kind = \"grotto\"", 1)),
        ("a parameter it has not", THEME.replacen("kind = \"cave\"", "kind = \"cave\"\ndepth = 1.0", 1)),
    ];
    for (what, text) in broken {
        assert_ne!(text, THEME, "{what}: the fixture changed nothing");
        assert!(generators::from_file(text.as_bytes()).is_err(), "a theme file with {what} reads");
    }
}
