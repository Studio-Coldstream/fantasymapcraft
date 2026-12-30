//! Stone and Timber's outdoors seen from above (D338): what every tree, bush, rock and reed keeps, so that a wood of them reads on a map
//! at a table and in print.

use fantasymapcraft_base::{Seed, blake3};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_pack::{Geometry, PartKind, Role, Symbol};
use packtool::generators::{self, Candidate};

const THEME: &[u8] = include_bytes!("../../../themes/stone-and-timber/theme.toml");
/// Each slot and how many drawings it has.
const SLOTS: [(&str, u64); 6] = [("tree.broadleaf", 4), ("tree.conifer", 3), ("tree.bare", 2), ("tree.bush", 3), ("terrain.rocks", 3), ("terrain.marsh", 3)];
const EXPECTED: &str = "8297a18add8f7f0d305907bb2aa42d7468cbcafa3f31d3c9ba8bd0e25dfaf614";
/// A cell in quanta of a drawing's box.
const CELL: f64 = 4096.0;

fn drawn() -> Vec<Candidate> {
    let theme = generators::from_file(THEME).unwrap();
    SLOTS.iter().flat_map(|&(slot, n)| generators::generate(&theme, Some(slot), &(1..=n).map(Seed).collect::<Vec<_>>()).unwrap()).collect()
}

fn of(s: &Symbol, which: impl Fn(Role, PartKind) -> bool) -> MultiPolygon {
    let mut out = MultiPolygon::empty();
    for part in s.parts().iter().filter(|p| which(p.role, p.kind)) {
        let Geometry::Fill(r) = &part.geometry else { panic!("all filled") };
        out = op(&out, r, BoolOp::Union);
    }
    out
}

fn op(a: &MultiPolygon, b: &MultiPolygon, how: BoolOp) -> MultiPolygon {
    boolean(a, b, how, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap()
}

fn cells(r: &MultiPolygon) -> f64 {
    r.twice_area() as f64 / 2.0 / CELL / CELL
}

/// The middle of its box, in cells from the anchor.
fn middle(s: &Symbol, r: &MultiPolygon) -> [f64; 2] {
    let (b, a) = (r.bounds().unwrap(), s.anchor());
    [((b.min().x + b.max().x) / 2 - a.x) as f64 / CELL, ((b.min().y + b.max().y) / 2 - a.y) as f64 / CELL]
}

#[test]
fn the_outdoors_match_the_one_expected_digest() {
    let mut bytes = Vec::new();
    drawn().iter().for_each(|c| bytes.extend(c.to_bytes().unwrap()));
    let digest: String = blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPECTED, "the outdoors' bytes changed: on another target, or without a new VERSION");
}

/// A shadow is the first part and one of its own, so a map can lay all of them beneath all crowns; it falls to the lower right, where nothing
/// of the thing itself is. A thing has few points, as a wood has hundreds of them.
#[test]
fn each_casts_one_shadow_apart_from_it_away_from_the_light() {
    for c in drawn() {
        let (s, name) = (&c.symbol, format!("{} {}", c.slot, c.seed.0));
        let first = &s.parts()[0];
        assert!(first.role == Role::Shadow && first.kind == PartKind::Shade, "{name}");
        let (shadow, body) = (of(s, |r, k| r == Role::Shadow && k == PartKind::Shade), of(s, |r, _| r != Role::Shadow));
        assert!(cells(&op(&shadow, &body, BoolOp::Intersection)) < 1e-3 && cells(&shadow) > 0.02, "{name}: {}", cells(&shadow));
        let (a, b) = (middle(s, &shadow), middle(s, &body));
        assert!(a[0] > b[0] && a[1] > b[1], "{name}: {a:?} {b:?}");
        let points: usize = s.parts().iter().map(|p| if let Geometry::Fill(r) = &p.geometry { r.rings().map(|r| r.points().len()).sum() } else { 0 }).sum();
        assert!(points < 1300, "{name}: {points} points");
    }
}

/// Without a colour each kind is told by how full its outline is of it: a leafy crown nearly whole, a conifer a star, a bare tree a few
/// boughs. A tree has a small spot at its trunk, and a bush none.
#[test]
fn the_kinds_are_told_by_shape_and_a_tree_shows_its_trunk() {
    let mut full: Vec<(String, f64)> = Vec::new();
    for c in drawn() {
        let (s, name) = (&c.symbol, format!("{} {}", c.slot, c.seed.0));
        let body = of(s, |r, _| r != Role::Shadow);
        let b = body.bounds().unwrap();
        let round = std::f64::consts::PI / 4.0 * ((b.max().x - b.min().x) as f64 / CELL) * ((b.max().y - b.min().y) as f64 / CELL);
        full.push((c.slot.to_string(), cells(&body) / round));
        let a = s.anchor();
        let spot = s.parts().iter().filter(|p| p.role == Role::Ink || p.role == Role::Wood).filter_map(|p| match &p.geometry {
            Geometry::Fill(r) => r.polygons().iter().find(|p| p.holes().is_empty() && inside(p.outer().points(), a)).map(|p| p.outer().bounds()),
            Geometry::Line(_) => None,
        });
        let across = spot.map(|b| (b.max().x - b.min().x) as f64 / CELL).fold(f64::INFINITY, f64::min);
        match c.slot.as_str() {
            "tree.broadleaf" | "tree.conifer" | "tree.bare" => assert!((0.05..0.5).contains(&across), "{name}: its trunk's spot is {across} cells"),
            _ => assert!(across > 0.5, "{name}: a spot of {across} cells"),
        }
    }
    let of = |slot: &str| full.iter().filter(|(s, _)| s == slot).map(|(_, f)| *f).collect::<Vec<f64>>();
    let least = |slot: &str| of(slot).into_iter().fold(f64::INFINITY, f64::min);
    let most = |slot: &str| of(slot).into_iter().fold(0.0, f64::max);
    assert!(least("tree.broadleaf") > most("tree.conifer") + 0.1 && least("tree.conifer") > most("tree.bare") + 0.1, "{full:?}");
}

/// A bare tree is no star (D344): its limbs leave the trunk at uneven gaps, and no two trees are turned copies of each other. Yet it is in
/// balance (D348): the middle of its wood lies near the trunk. Two that the owner turned down as too heavy on one side had it 0.20 and 0.15
/// of their radius away, the two approved have it 0.01 and 0.11.
#[test]
fn a_bare_trees_limbs_are_uneven_and_in_balance_about_its_trunk() {
    let theme = generators::from_file(THEME).unwrap();
    let params = theme.slots.iter().find(|s| s.id == "tree.bare").unwrap().params().unwrap();
    let radii: Vec<f64> = params["radius"].as_array().unwrap().iter().map(|r| r.as_float().unwrap() * CELL).collect();
    let mut reaches: Vec<Vec<f64>> = Vec::new();
    for (c, radius) in generators::generate(&theme, Some("tree.bare"), &[1, 2].map(Seed)).unwrap().iter().zip(radii) {
        let (wood, a) = (of(&c.symbol, |r, _| r == Role::Wood || r == Role::Ink), c.symbol.anchor());
        let within = |turn: f64, r: f64| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(turn);
            let p = GridPoint::new(a.x + (r * CELL * cos) as i64, a.y + (r * CELL * sin) as i64);
            wood.polygons().iter().any(|q| inside(q.outer().points(), p) && !q.holes().iter().any(|h| inside(h.points(), p)))
        };
        // Where the limbs cross a ring three quarters of a cell from the trunk.
        const TURNS: usize = 720;
        let on: Vec<bool> = (0..TURNS).map(|i| within(i as f64 / TURNS as f64, 0.75)).collect();
        let starts: Vec<usize> = (0..TURNS).filter(|&i| on[i] && !on[(i + TURNS - 1) % TURNS]).collect();
        let gaps: Vec<usize> = (0..starts.len()).map(|i| (starts[(i + 1) % starts.len()] + TURNS - starts[i] - 1) % TURNS + 1).collect();
        let (least, most) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
        assert!(starts.len() > 2 && *most > 2 * least, "{}: {gaps:?}", c.seed.0);
        // How far the wood reaches each way.
        let reach = |i: usize| (1..60).map(|k| f64::from(k) * 0.05).filter(|r| within(i as f64 / 36.0, *r)).fold(0.0, f64::max);
        reaches.push((0..36).map(reach).collect());
        let heavy = weight(&wood);
        let off = (heavy[0] - a.x as f64).hypot(heavy[1] - a.y as f64) / radius;
        assert!(off < 0.13, "{}: heavy on one side: the middle of its wood is {off} of its radius from the trunk", c.seed.0);
    }
    let apart = |turn: usize| (0..36).map(|i| (reaches[0][i] - reaches[1][(i + turn) % 36]).abs()).sum::<f64>() / 36.0;
    assert!((0..36).all(|turn| apart(turn) > 0.15), "{:?}", (0..36).map(apart).collect::<Vec<_>>());
}

/// Where `r` would balance on a point: the middle of its area.
fn weight(r: &MultiPolygon) -> [f64; 2] {
    let (mut twice, mut sum) = (0.0, [0.0; 2]);
    for ring in r.rings() {
        for (p, q) in ring.points().iter().zip(ring.points().iter().cycle().skip(1)) {
            let (p, q) = ([p.x as f64, p.y as f64], [q.x as f64, q.y as f64]);
            let part = p[0] * q[1] - q[0] * p[1];
            twice += part;
            sum = [sum[0] + part * (p[0] + q[0]), sum[1] + part * (p[1] + q[1])];
        }
    }
    sum.map(|s| s / (3.0 * twice))
}

fn inside(ring: &[GridPoint], p: GridPoint) -> bool {
    let edges = ring.iter().zip(ring.iter().cycle().skip(1));
    let crossed =
        |a: &GridPoint, b: &GridPoint| (a.y > p.y) != (b.y > p.y) && (p.x as f64) < (b.x - a.x) as f64 * (p.y - a.y) as f64 / (b.y - a.y) as f64 + a.x as f64;
    edges.filter(|(a, b)| crossed(a, b)).count() % 2 == 1
}
