//! The creatures of legend that stand on land, in both World hands: their bytes (E1), every relation a drawing by itself keeps at
//! other seeds than the sheet's, four poses that differ, and what each of them is known by.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use packtool::check::{self, Input, Rules};
use packtool::generators::Theme;
use packtool::hand::covers;

use crate::vale::{bounds, digests, drawn, op, parts, themes};

/// What the creatures' slots begin with.
pub(crate) const PREFIX: &str = "ornament.creature.";
const CREATURES: [&str; 7] = ["centaur", "cyclops", "dragon", "golem", "mimic", "warg", "watcher"];
/// The one expected digest of each theme's creatures, each at its slot's own seeds.
const EXPECTED: [(&str, &str); 2] = [
    ("parchment", "1455f0fce35756b5f2fe25fbaf756bd2a4782cc8d36c53432cf79d0265a8e281"),
    ("pencil", "13edd6cf230040c617f8bc4396c3d2e6529d59b3d4b1b9e411e128a19a2cd7ef"),
];

fn poses(theme: &Theme, creature: &str) -> Vec<Symbol> {
    drawn(theme, &format!("{PREFIX}{creature}"), 1..=4).into_iter().map(|c| c.symbol).collect()
}

/// What it hides of the map behind it: its filled body.
fn body(s: &Symbol) -> MultiPolygon {
    parts(s, |_, kind| kind == PartKind::Fill)
}

/// How far above the ground it stands on its lowest and its highest point are, in quanta of the map.
fn reach(s: &Symbol) -> [i64; 2] {
    let b = bounds(&body(s));
    [b.max().y, b.min().y].map(|y| (s.anchor().y - y) * s.info().default_size / s.size().x)
}

#[test]
fn the_creatures_match_the_one_expected_digest() {
    let expected = EXPECTED.map(|(id, digest)| (id.to_owned(), digest.to_owned()));
    assert_eq!(digests(|slot| slot.starts_with(PREFIX)), expected, "bytes changed: on another target, or without a new VERSION");
}

/// Two rounds of the poses past the sheet's keep what is asked of one drawing: within its budget, inside its box and over its footprint.
#[test]
fn a_creature_keeps_the_relations_of_one_drawing_at_other_seeds() {
    for theme in themes() {
        for creature in CREATURES {
            for c in drawn(&theme, &format!("{PREFIX}{creature}"), 5..=12) {
                let input = Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() };
                let report = check::check(&[input], &Rules::default());
                assert!(report.passed(), "{}: {:#?}", theme.id, report.lines());
            }
        }
    }
}

/// No ground is painted round a creature, nor a box: only the hill a cyclops looks over is the land's own. Its poses are four
/// drawings, none over another by three quarters.
#[test]
fn a_creature_stands_on_open_ground_in_four_poses() {
    for theme in themes() {
        for creature in CREATURES {
            let mut shapes: Vec<MultiPolygon> = Vec::new();
            for (pose, s) in poses(&theme, creature).iter().enumerate() {
                let name = format!("{} {creature} pose {}", theme.id, pose + 1);
                let hill = creature == "cyclops" && pose == 3;
                assert!(hill || s.parts().iter().all(|p| !matches!(p.role, Role::Ground | Role::Sea)), "{name}: a ground of its own");
                let (body, b) = (body(s), bounds(&parts(s, |_, _| true)));
                let boxed = 2 * i128::from(b.max().x - b.min().x) * i128::from(b.max().y - b.min().y);
                assert!(body.twice_area() * 10 < boxed * 8, "{name}: as good as a box");
                let at = s.anchor();
                let moved = |p: &GridPoint| GridPoint::new(p.x - at.x, p.y - at.y);
                let rings: Vec<Vec<GridPoint>> = body.rings().map(|r| r.points().iter().map(moved).collect()).collect();
                shapes.push(MultiPolygon::from_loops(&rings, &Limits::default(), &BooleanBudget::default()).unwrap());
            }
            for (i, a) in shapes.iter().enumerate() {
                for b in &shapes[i + 1..] {
                    let (both, either) = (op(a, b, BoolOp::Intersection).twice_area(), op(a, b, BoolOp::Union).twice_area());
                    assert!(both * 4 < either * 3, "{} {creature}: two poses alike", theme.id);
                }
            }
        }
    }
}

/// A golem that stands is more than twice as high as the tallest tree and higher than every other creature. A watcher hangs clear of the
/// ground, and so does a dragon in flight; what walks has its feet on it.
#[test]
fn a_golem_towers_and_what_flies_is_clear_of_the_ground() {
    for theme in themes() {
        let trees = ["tree.broadleaf", "tree.conifer", "tree.conifer.slender"];
        let tree = trees.iter().flat_map(|slot| drawn(&theme, slot, 1..=4)).map(|c| reach(&c.symbol)[1]).max().unwrap();
        let golem = reach(&poses(&theme, "golem")[0])[1];
        assert!(golem > 2 * tree, "{}: a golem {golem} high, a tree {tree}", theme.id);
        for creature in CREATURES {
            for (pose, s) in poses(&theme, creature).iter().enumerate() {
                let [low, high] = reach(s);
                let name = format!("{} {creature} pose {}", theme.id, pose + 1);
                assert!(creature == "golem" || high < golem, "{name}: higher than the golem");
                let flies = creature == "watcher" || (creature == "dragon" && pose == 0);
                // A twentieth of its height is a foot's.
                assert!(if flies { low * 20 > high } else { low * 20 <= high }, "{name}: its lowest point is {low} above the ground, its highest {high}");
            }
        }
    }
}

/// A watcher is a wheel, open between its rims, with an eye in the middle of it; a mimic has a mouth that stands wide open and dark.
#[test]
fn a_watcher_is_an_open_wheel_and_a_mimic_has_a_mouth() {
    for theme in themes() {
        for (pose, s) in poses(&theme, "watcher").iter().enumerate() {
            let body = body(s);
            let holes = body.polygons().iter().map(|p| p.holes().len()).sum::<usize>();
            assert!(holes >= 4, "{} watcher pose {}: {holes} openings", theme.id, pose + 1);
        }
        // How much of it is dark all over, not a line: the places, a sixtieth of its breadth apart, where ink alone fills four
        // by four of them.
        let darkness = |s: &Symbol| {
            let ink = parts(s, |role, kind| (role == Role::Ink && kind == PartKind::Ink) || kind == PartKind::Accent);
            let b = bounds(&ink);
            let step = (b.max().x - b.min().x) / 60;
            let (across, down) = (60usize, usize::try_from((b.max().y - b.min().y) / step).unwrap());
            let mut above = vec![0usize; across + 1];
            let mut dark = 0;
            for y in 0..down {
                let mut row = vec![0usize; across + 1];
                for x in 0..across {
                    let at = GridPoint::new(b.min().x + step * i64::try_from(x).unwrap() + step / 2, b.min().y + step * i64::try_from(y).unwrap() + step / 2);
                    if covers(&ink, at) {
                        row[x + 1] = 1 + row[x].min(above[x]).min(above[x + 1]);
                        dark += usize::from(row[x + 1] >= 4);
                    }
                }
                above = row;
            }
            dark
        };
        let mouth = poses(&theme, "mimic").iter().map(darkness).min().unwrap();
        let without = poses(&theme, "centaur").iter().map(darkness).max().unwrap();
        assert!(mouth > 3 * without.max(1), "{}: a mimic is dark in {mouth} places, a centaur in {without}", theme.id);
    }
}
