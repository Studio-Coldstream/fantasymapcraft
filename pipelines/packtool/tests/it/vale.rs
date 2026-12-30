//! The drawings for valleys and farmland, in both World hands (`ink.vale`, `pencil.vale`): their bytes (E1), every relation
//! of E6 on the seeds a sheet shows, houses that lie free of each other and make a hamlet, a village and a town, faces dark
//! on the side away from the light, and what each of the others is drawn for: hills heavier than the older ones, a crown
//! on boughs that show, furrows that close up, a ring with an open middle; houses in clusters, six low mountains that differ,
//! withered trees, a compass with its letters, a frame's corner; three sea monsters in open water; slender conifers and hatched mountains; animals and
//! great landmarks; an old landscape's houses close together, plain star, stepped corners, mountains in a fine line, dam, arches, keep
//! and pine. Wrong parameters are refused.

use fantasymapcraft_base::{Limits, Seed, blake3};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_pack::{Geometry, PartKind, Role, Symbol, SymbolPart, View};
use packtool::check::{self, Input, Relation, Rules};
use packtool::generators::{self, Candidate, Slot, Theme};
use packtool::hand::{covers, rect};
use packtool::policy::Repo;

/// The one expected digest of each theme's drawings, each slot at its own seeds: BLAKE3 of their files, in order (E1; the
/// gate runs it on every target).
const EXPECTED: [(&str, &str); 2] = [
    ("parchment", "17199acf152e9ad87a144018b9dfb9663a89db67f651b906da1309cdb2b786a8"),
    ("pencil", "0e38e56cd07e1000774716d0d5ed85f81e972995410684a8e32ff6964f10a742"),
];

/// The slots drawn after those, by the same generators, with a digest of their own: the drawings of the older ones do not
/// change with them.
const NEWER: [&str; 8] = [
    "ornament.compass.lettered",
    "ornament.corner",
    "settlement.hamlet.clustered",
    "settlement.town.clustered",
    "settlement.village.clustered",
    "terrain.mountain.low.more",
    "tree.bare",
    "tree.dry",
];
const EXPECTED_NEWER: [(&str, &str); 2] = [
    ("parchment", "5bd9dee703edc56e42772c9fe125b9c67777d253f403ab69c8d9b4c0504637be"),
    ("pencil", "ba67f46e8a33b18f7dd15f5e23966da9766521c7bc99c0ca550ed946edb3188c"),
];

/// The sea monsters, drawn after those again, with their digest.
const SEA: [&str; 3] = ["ornament.sea.kraken", "ornament.sea.leviathan", "ornament.sea.serpent"];
const EXPECTED_SEA: [(&str, &str); 2] = [
    ("parchment", "40f80ca807a325d9f27955b8db05deff0b74f44dd6a9897b0e4b8358674dab55"),
    ("pencil", "807a6294195d91a5c505053c26bf431aae6175fb5fc344315861220d0e9218fd"),
];

/// The slender conifer and the hatched low mountains, drawn after the monsters, with their digest.
const WOODS: [&str; 2] = ["terrain.mountain.low.hatched", "tree.conifer.slender"];
const EXPECTED_WOODS: [(&str, &str); 2] = [
    ("parchment", "0f318591cfca4b450c711e60fcae7bd759e962be88810ea4d5ef16121aba99fc"),
    ("pencil", "3482c6d4a934407551a4934f8c5f052abfc45b2f8789e5ef904ce13f9bd588a9"),
];

/// The hatched low mountains drawn anew with short shades, all eight, with their digest; and those of each round of eight that were taken.
const SHORT: &str = "terrain.mountain.low.hatched.short";
const EXPECTED_SHORT: [(&str, &str); 2] = [
    ("parchment", "d27b0683802b0bdfab15e53ff0872d5f34749f9a9bcb069927c2186e85cc4c4d"),
    ("pencil", "a70378dd3167ee13fd5dc11351feaed17391aaa0a389f463f7318d1b6b5fb5e0"),
];
const TAKEN: [u64; 6] = [1, 2, 3, 4, 6, 8];

/// The great landmarks and the animals, drawn after those, with their digest.
const LAND: [&str; 12] = [
    "landmark.lighthouse",
    "landmark.pyramid",
    "landmark.temple.columns",
    "ornament.land.bear",
    "ornament.land.camel",
    "ornament.land.elephant",
    "ornament.land.elk",
    "ornament.land.kangaroo",
    "ornament.land.lion",
    "ornament.land.llama",
    "ornament.land.penguin",
    "ornament.land.stag",
];
const EXPECTED_LAND: [(&str, &str); 2] = [
    ("parchment", "ab52b45849069bb9f45c507cfd826f3036a40b6f6f8f476345f8b8ef197b8508"),
    ("pencil", "4eb7705d716a08ce932089e193dee6fb4e5832d1ef2b60f135b6bfa4053d9808"),
];

/// The old landscape's, drawn after those and the creatures, with their digest.
const OLD: [&str; 10] = [
    "landmark.arches",
    "landmark.dam",
    "landmark.keep",
    "ornament.compass.star",
    "ornament.corner.stepped",
    "ornament.corner.stepped.double",
    "settlement.town.close",
    "settlement.village.close",
    "terrain.mountain.low.fine",
    "tree.pine",
];
const EXPECTED_OLD: [(&str, &str); 2] = [
    ("parchment", "cc9f007cf2fb057452d1408f84368785b0e443bafa7fe4ddc72c7ef226d7f5bd"),
    ("pencil", "4946628dbb4009627f64db5561c7493bdf43f25147633a0a5094c0056b476ac1"),
];

/// The settlements in clusters, by size.
const CLUSTERED: [&str; 3] = ["settlement.hamlet.clustered", "settlement.village.clustered", "settlement.town.clustered"];

/// The loose settlements, by size.
const LOOSE: [&str; 3] = ["settlement.hamlet.loose", "settlement.village.loose", "settlement.town.loose"];

pub(crate) fn themes() -> [Theme; 2] {
    EXPECTED.map(|(id, _)| generators::theme(&Repo::here().unwrap(), id).unwrap())
}

fn slots(theme: &Theme) -> impl Iterator<Item = &Slot> {
    theme.slots.iter().filter(|s| s.generator.id.ends_with(".vale"))
}

pub(crate) fn drawn(theme: &Theme, slot: &str, seeds: std::ops::RangeInclusive<u64>) -> Vec<Candidate> {
    generators::generate(theme, Some(slot), &seeds.map(Seed).collect::<Vec<_>>()).unwrap()
}

pub(crate) fn op(a: &MultiPolygon, b: &MultiPolygon, how: BoolOp) -> MultiPolygon {
    boolean(a, b, how, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// The parts of `symbol` that `which` picks, as one region.
pub(crate) fn parts(symbol: &Symbol, which: impl Fn(Role, PartKind) -> bool) -> MultiPolygon {
    symbol.parts().iter().filter(|p| which(p.role, p.kind)).fold(MultiPolygon::empty(), |out, p| match &p.geometry {
        Geometry::Fill(r) => op(&out, r, BoolOp::Union),
        Geometry::Line(_) => out,
    })
}

/// The marks: the pen's and the pencil's lines and pressed places.
fn marks(symbol: &Symbol) -> MultiPolygon {
    parts(symbol, |role, kind| (role == Role::Ink || role == Role::Settlement) && kind != PartKind::Fill)
}

pub(crate) fn bounds(region: &MultiPolygon) -> GridRect {
    region.bounds().unwrap()
}

/// `region` inside the box from `(x0, y0)` to `(x1, y1)`.
fn within(region: &MultiPolygon, x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    op(region, &rect(GridPoint::new(x0, y0), GridPoint::new(x1, y1)).unwrap(), BoolOp::Intersection)
}

pub(crate) fn pieces(region: &MultiPolygon) -> Vec<MultiPolygon> {
    region.polygons().iter().map(|p| MultiPolygon::new([p.clone()])).collect()
}

/// The digest of each theme's drawings in the slots `which` picks, each at its own seeds.
pub(crate) fn digests(which: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    let digest = |theme: &Theme| {
        let mut bytes = Vec::new();
        for slot in slots(theme).filter(|s| which(s.id.as_ref())) {
            for c in generators::generate(theme, Some(&slot.id), &theme.seeds_of(slot)).unwrap() {
                bytes.extend(c.to_bytes().unwrap());
            }
        }
        blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    themes().iter().map(|theme| (theme.id.to_string(), digest(theme))).collect()
}

#[test]
fn the_vale_drawings_match_the_one_expected_digest() {
    let owned = |of: [(&str, &str); 2]| of.map(|(id, digest)| (id.to_owned(), digest.to_owned()));
    let why = "bytes changed: on another target, or without a new VERSION";
    let later = |slot: &str| [&NEWER[..], &SEA, &WOODS, &LAND, &OLD, &[SHORT]].concat().contains(&slot) || slot.starts_with(crate::creatures::PREFIX);
    assert_eq!(digests(|slot| !later(slot)), owned(EXPECTED), "the vale drawings' {why}");
    assert_eq!(digests(|slot| NEWER.contains(&slot)), owned(EXPECTED_NEWER), "the newer drawings' {why}");
    assert_eq!(digests(|slot| SEA.contains(&slot)), owned(EXPECTED_SEA), "the sea monsters' {why}");
    assert_eq!(digests(|slot| WOODS.contains(&slot)), owned(EXPECTED_WOODS), "the slender conifers' and hatched mountains' {why}");
    assert_eq!(digests(|slot| slot == SHORT), owned(EXPECTED_SHORT), "the short shades' {why}");
    assert_eq!(digests(|slot| LAND.contains(&slot)), owned(EXPECTED_LAND), "the animals' and great landmarks' {why}");
    assert_eq!(digests(|slot| OLD.contains(&slot)), owned(EXPECTED_OLD), "the old landscape's {why}");
}

#[test]
fn the_sheets_seeds_keep_every_relation() {
    for theme in themes() {
        let mut inputs = Vec::new();
        for slot in slots(&theme) {
            let candidates = generators::generate(&theme, Some(&slot.id), &theme.seeds_of(slot)).unwrap();
            inputs.extend(candidates.iter().map(|c| Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() }));
        }
        let report = check::check(&inputs, &Rules::default());
        assert!(report.passed(), "{}: {:#?}", theme.id, report.lines());
        assert_eq!(report.slots.len(), slots(&theme).count(), "{}: every slot is compared", theme.id);
    }
}

/// Other seeds than the sheet's keep what is asked of a drawing by itself too: none too heavy, cut by its box or off its base.
#[test]
fn the_newer_slots_keep_the_relations_of_one_drawing_at_other_seeds() {
    for theme in themes() {
        // The monsters, animals and landmarks take their four poses by turns: two rounds past the sheet's.
        for (slot, seeds) in
            NEWER.into_iter().chain(WOODS).chain(OLD).chain([SHORT]).map(|slot| (slot, 1..=24)).chain(SEA.into_iter().chain(LAND).map(|slot| (slot, 5..=12)))
        {
            for c in drawn(&theme, slot, seeds) {
                let input = Input { source: format!("{}/{}", c.slot, c.file_name()), bytes: c.to_bytes().unwrap() };
                let report = check::check(&[input], &Rules::default());
                assert!(report.passed(), "{}: {:#?}", theme.id, report.lines());
            }
        }
    }
}

/// A clustered settlement or a dry tree that has lost what stood in the middle of it still fills the same place, and is found
/// out by itself and among its siblings.
#[test]
fn a_drawing_whose_middle_is_gone_is_refused_though_it_fills_the_same_place() {
    let around = |s: &Symbol| bounds(&parts(s, |_, _| true));
    for theme in themes() {
        for slot in CLUSTERED.into_iter().chain(["tree.dry"]) {
            let input = |name: &str, c: &Candidate| Input { source: format!("{slot}/{name}.toml"), bytes: c.to_bytes().unwrap() };
            let whole = generators::generate(&theme, Some(slot), &theme.seeds_of(theme.slot(slot).unwrap())).unwrap();
            for mut broken in whole.clone() {
                let (name, s, b) = (format!("{} {slot} seed {}", theme.id, broken.seed.0), broken.symbol.clone(), around(&broken.symbol));
                // Half the place each way, in the middle: all but what stands along its edges.
                let (dx, dy) = ((b.max().x - b.min().x) / 4, (b.max().y - b.min().y) / 4);
                let gone = rect(GridPoint::new(b.min().x + dx, b.min().y + dy), GridPoint::new(b.max().x - dx, b.max().y - dy)).unwrap();
                let left = s.parts().iter().filter_map(|p| match &p.geometry {
                    Geometry::Fill(r) => {
                        Some(op(r, &gone, BoolOp::Difference)).filter(|r| !r.is_empty()).map(|r| SymbolPart { geometry: Geometry::Fill(r), ..p.clone() })
                    }
                    Geometry::Line(_) => Some(p.clone()),
                });
                broken.symbol = Symbol::new(s.info().clone(), s.size(), s.anchor(), s.footprint().clone(), left.collect()).unwrap();
                assert_eq!(around(&broken.symbol), b, "{name}: the fixture fills another place");
                let mut set = vec![input("broken", &broken)];
                for siblings in [false, true] {
                    if siblings {
                        set.extend(whole.iter().filter(|c| c.seed != broken.seed).map(|c| input(&c.seed.0.to_string(), c)));
                    }
                    let report = check::check(&set, &Rules::default());
                    let found: Vec<_> = report.findings.iter().map(|f| (f.relation, f.sources.clone())).collect();
                    assert_eq!(found, [(Relation::Family, vec![format!("{slot}/broken.toml")])], "{name}: {:#?}", report.lines());
                }
            }
        }
    }
}

/// Every house of a loose settlement lies free of the others, pens and all, and nothing is drawn but the houses: no wall,
/// no tower, no line along the ground. There are as many as the slot says, so a hamlet, a village and a town differ.
#[test]
fn loose_houses_lie_free_of_each_other_and_number_what_their_slot_says() {
    for theme in themes() {
        let mut most = 0;
        for slot in LOOSE {
            let params = theme.slot(slot).unwrap().params().unwrap();
            let count: Vec<usize> = params["shape"]["count"].as_array().unwrap().iter().map(|n| n.as_integer().unwrap() as usize).collect();
            assert!(count[0] > most, "{} {slot}: no larger than the size below it", theme.id);
            most = count[1];
            let mut seen = Vec::new();
            for c in drawn(&theme, slot, 1..=32) {
                let name = format!("{} {slot} seed {}", theme.id, c.seed.0);
                let all = pieces(&parts(&c.symbol, |_, _| true));
                assert!((count[0]..=count[1]).contains(&all.len()), "{name}: {} things lie apart, not {count:?} houses", all.len());
                seen.push(all.len());
                let lit = parts(&c.symbol, |role, kind| role == Role::Paper && kind == PartKind::Fill);
                assert!(all.iter().all(|house| !op(house, &lit, BoolOp::Intersection).is_empty()), "{name}: something that is no house");
            }
            // The larger numbers are drawn too, not given up for want of room.
            let large = seen.iter().filter(|&&n| 2 * n > count[0] + count[1]).count();
            assert!(large * 4 > seen.len() && seen.contains(&count[1]), "{} {slot}: {seen:?} houses", theme.id);
        }
    }
}

/// The light comes from the upper left: a face in shade lies on its body, and on its right; house by house, stone by stone.
#[test]
fn every_dark_face_lies_on_its_body_away_from_the_light() {
    for theme in themes() {
        for slot in LOOSE.into_iter().chain(["landmark.tents", "terrain.boulder", "landmark.stones.ring"]) {
            for c in drawn(&theme, slot, 1..=12) {
                let name = format!("{} {slot} seed {}", theme.id, c.seed.0);
                let body = parts(&c.symbol, |_, kind| kind == PartKind::Fill);
                let shade = parts(&c.symbol, |role, kind| role == Role::Shade && kind == PartKind::Shade);
                // The pencil tones a roof all over: what is held is the walls'.
                let shade = if LOOSE.contains(&slot) && theme.id == "pencil" { op(&shade, &tiles(&c.symbol), BoolOp::Difference) } else { shade };
                assert!(!shade.is_empty(), "{name}: no shade");
                assert!(op(&shade, &body, BoolOp::Difference).twice_area() * 1000 <= shade.twice_area(), "{name}: the shade reaches past the bodies");
                for piece in pieces(&body) {
                    let (b, dark) = (bounds(&piece), op(&shade, &piece, BoolOp::Intersection));
                    if dark.is_empty() {
                        continue;
                    }
                    let mid = (b.min().x + b.max().x) / 2;
                    let half = |x0: i64, x1: i64| within(&dark, x0, b.min().y - 1, x1, b.max().y + 1).twice_area();
                    assert!(half(mid, b.max().x + 1) > half(b.min().x - 1, mid), "{name}: a body is not darker on the side away from the light");
                }
            }
        }
    }
}

/// The upper part of each house, where its roof is.
fn tiles(symbol: &Symbol) -> MultiPolygon {
    let body = parts(symbol, |_, kind| kind == PartKind::Fill);
    pieces(&body).iter().fold(MultiPolygon::empty(), |out, house| {
        let b = bounds(house);
        op(&out, &within(house, b.min().x - 1, b.min().y - 1, b.max().x + 1, b.min().y + (b.max().y - b.min().y) * 6 / 10), BoolOp::Union)
    })
}

/// A bold hill's stroke is heavier than the older hills' line: a third as thick again and more where each stands highest.
#[test]
fn bold_hills_are_drawn_heavier_than_the_older_ones() {
    for theme in themes() {
        // How thick the skyline is at its highest point.
        let thick = |c: &Candidate| {
            let ink = marks(&c.symbol);
            let b = bounds(&ink);
            let top = ink.rings().flat_map(|r| r.points()).filter(|p| p.y == b.min().y).map(|p| p.x).min().unwrap();
            let slice = within(&ink, top - 32, b.min().y - 1, top + 32, b.max().y + 1);
            let line = pieces(&slice).into_iter().map(|p| bounds(&p)).min_by_key(|b| b.min().y).unwrap();
            line.max().y - line.min().y
        };
        let older = ["terrain.hill", "terrain.hill.soft"].iter().flat_map(|slot| drawn(&theme, slot, 1..=12)).map(|c| thick(&c)).max().unwrap();
        for c in drawn(&theme, "terrain.hill.bold", 1..=12) {
            assert!(thick(&c) * 3 > older * 4, "{} seed {}: {} thick beside {older}", theme.id, c.seed.0, thick(&c));
        }
    }
}

/// The open tree stands higher on its trunk than the older broadleaf, and its trunk has forked before it reaches the leaves,
/// so that its boughs show.
#[test]
fn the_open_trees_boughs_show_below_its_crown() {
    for theme in themes() {
        let crown = |c: &Candidate| bounds(&parts(&c.symbol, |role, kind| role == Role::Forest && kind == PartKind::Fill));
        // How much of the tree's height lies below its leaves, per mille.
        let below = |c: &Candidate| {
            let (base, leaves) = (c.symbol.anchor().y, crown(c));
            (base - leaves.max().y) * 1000 / (base - leaves.min().y)
        };
        let older = drawn(&theme, "tree.broadleaf", 1..=12).iter().map(below).max().unwrap();
        for c in drawn(&theme, "tree.broadleaf.open", 1..=12) {
            let leaves = crown(&c);
            // An eighth of the way down to the ground, clear of the leaves' outline.
            let y = leaves.max().y + (c.symbol.anchor().y - leaves.max().y) / 8;
            let boughs = pieces(&within(&marks(&c.symbol), leaves.min().x, y, leaves.max().x, y + 16)).len();
            assert!(below(&c) > older && boughs > 1, "{} seed {}: {} per mille beside {older}, {boughs} boughs", theme.id, c.seed.0, below(&c));
        }
    }
}

/// A field closes up as it runs away from the viewer: its far edge is shorter than its near one, and lies over it.
#[test]
fn a_fields_furrows_close_up_away_from_the_viewer() {
    for theme in themes() {
        for c in drawn(&theme, "terrain.field", 1..=16) {
            let ink = marks(&c.symbol);
            let b = bounds(&ink);
            let tall = b.max().y - b.min().y;
            let across = |from: i64, to: i64| bounds(&within(&ink, b.min().x - 1, b.min().y + tall * from / 10, b.max().x + 1, b.min().y + tall * to / 10));
            let (far, near) = (across(1, 3), across(8, 10));
            let wide = |b: GridRect| b.max().x - b.min().x;
            assert!(wide(far) * 10 < wide(near) * 9, "{} seed {}: {} far, {} near", theme.id, c.seed.0, wide(far), wide(near));
        }
    }
}

/// The ring reads as one: nothing stands in its middle, and stones stand on every side of it.
#[test]
fn a_ring_of_stones_is_open_in_the_middle_with_stones_all_round() {
    for theme in themes() {
        for c in drawn(&theme, "landmark.stones.ring", 1..=16) {
            let all = parts(&c.symbol, |_, _| true);
            let stones = parts(&c.symbol, |role, kind| role == Role::Paper && kind == PartKind::Fill);
            let b = bounds(&all);
            let (mx, my) = ((b.min().x + b.max().x) / 2, (b.min().y + b.max().y) / 2);
            let (w, h) = (b.max().x - b.min().x, b.max().y - b.min().y);
            let name = format!("{} seed {}", theme.id, c.seed.0);
            assert!(
                !covers(&all, GridPoint::new(mx, my)) && within(&stones, mx - w / 6, my - h / 16, mx + w / 6, my + h / 16).is_empty(),
                "{name}: the middle is not open"
            );
            let sides = [
                [b.min().x - 1, b.min().y, b.min().x + w / 5, b.max().y],
                [b.max().x - w / 5, b.min().y, b.max().x + 1, b.max().y],
                [mx - w / 4, b.min().y - 1, mx + w / 4, my],
                [mx - w / 4, my, mx + w / 4, b.max().y + 1],
            ];
            assert!(sides.iter().all(|s| !within(&stones, s[0], s[1], s[2], s[3]).is_empty()), "{name}: a side has no stone");
        }
    }
}

/// A settlement in clusters is houses larger than the loose ones, most of them touching, with one or more apart; a town is two
/// clusters with a lane between them.
#[test]
fn clustered_houses_are_larger_and_stand_together_but_for_a_few() {
    for theme in themes() {
        let wide = |p: &MultiPolygon| bounds(p).max().x - bounds(p).min().x;
        let loose =
            drawn(&theme, "settlement.village.loose", 1..=12).iter().flat_map(|c| pieces(&parts(&c.symbol, |_, _| true))).map(|p| wide(&p)).max().unwrap();
        let mut alone = 0;
        for slot in CLUSTERED {
            let params = theme.slot(slot).unwrap().params().unwrap();
            let least = params["shape"]["count"][0].as_integer().unwrap() as usize;
            for c in drawn(&theme, slot, 1..=24) {
                let name = format!("{} {slot} seed {}", theme.id, c.seed.0);
                let mut all = pieces(&parts(&c.symbol, |_, _| true));
                all.sort_by_key(|p| std::cmp::Reverse(p.twice_area()));
                let narrowest = all.iter().map(&wide).min().unwrap();
                assert!(narrowest > loose, "{name}: a house {narrowest} wide beside loose ones of {loose}");
                assert!(all.len() < least, "{name}: {} pieces, as many as houses", all.len());
                assert!(all[0].twice_area() * 2 > all[all.len() - 1].twice_area() * 3 || all.len() == 1, "{name}: no cluster");
                alone += usize::from(all.len() > 1);
                if slot == CLUSTERED[2] {
                    let house = all[all.len() - 1].twice_area();
                    assert!(all.len() > 3 && all[1].twice_area() > 2 * house, "{name}: not two clusters and houses apart");
                }
            }
        }
        assert!(alone > 60, "{}: only {alone} of 72 have a house apart", theme.id);
    }
}

/// The low mountains to mix with the older ones are as high as those, and the six of a round are six shapes: tops to the
/// left and to the right, one top, two and more, narrow ones and broad. Their shaded sides lie on them.
#[test]
fn six_low_mountains_differ_and_stand_as_high_as_the_older_ones() {
    for theme in themes() {
        let body = |c: &Candidate| parts(&c.symbol, |role, kind| role == Role::Ground && kind == PartKind::Fill);
        let high = |c: &Candidate| c.symbol.anchor().y - bounds(&body(c)).min().y;
        let older: Vec<i64> = drawn(&theme, "terrain.mountain.low", 1..=24).iter().map(high).collect();
        let (low, tall) = (*older.iter().min().unwrap(), *older.iter().max().unwrap());
        for (slot, round) in ["terrain.mountain.low.more", "terrain.mountain.low.hatched", SHORT, "terrain.mountain.low.fine"]
            .into_iter()
            .flat_map(|slot| (0..4).map(move |round| (slot, round)))
        {
            let mut shapes = Vec::new();
            let seeds = if slot == SHORT { TAKEN.map(|n| 8 * round + n) } else { [1, 2, 3, 4, 5, 6].map(|n| 6 * round + n) };
            for c in generators::generate(&theme, Some(slot), &seeds.map(Seed)).unwrap() {
                let name = format!("{} {slot} seed {}", theme.id, c.seed.0);
                let (land, h) = (body(&c), high(&c));
                assert!(h * 10 > low * 8 && h * 10 < tall * 12, "{name}: {h} high beside {low} to {tall}");
                let shade = parts(&c.symbol, |role, kind| role == Role::Shade && kind == PartKind::Shade);
                assert!(!shade.is_empty() && op(&shade, &land, BoolOp::Difference).twice_area() * 100 <= shade.twice_area(), "{name}: shade off the mountain");
                // The skyline in 48 slices, as heights; a top is higher than what lies between it and the next by a tenth.
                let (b, slices) = (bounds(&land), 48);
                let wide = b.max().x - b.min().x;
                let at = |k: i64| b.min().x + wide * k / slices;
                let line: Vec<i64> =
                    (0..slices).map(|k| bounds(&within(&land, at(k), b.min().y - 1, at(k + 1), b.max().y + 1))).map(|s| b.max().y - s.min().y).collect();
                let (mut tops, mut dip, mut peak, mut rising) = (0, 0, 0, true);
                for &y in &line {
                    if rising {
                        peak = peak.max(y);
                        if peak - y > h / 10 {
                            (tops, rising, dip) = (tops + 1, false, y);
                        }
                    } else {
                        dip = dip.min(y);
                        if y - dip > h / 10 {
                            (rising, peak) = (true, y);
                        }
                    }
                }
                let summit = line.iter().enumerate().max_by_key(|(_, y)| **y).map(|(k, _)| k as i64 * 100 / slices).unwrap();
                shapes.push((wide, tops, summit));
            }
            let widths: Vec<i64> = shapes.iter().map(|s| s.0).collect();
            assert!(widths.iter().max().unwrap() * 10 > widths.iter().min().unwrap() * 14, "{} {slot} round {round}: all as broad, {widths:?}", theme.id);
            let one = |of: &dyn Fn(i64) -> bool| shapes.iter().any(|s| s.1 == 1 && of(s.2));
            assert!(one(&|x| x < 45) && one(&|x| x > 55) && shapes.iter().any(|s| s.1 >= 2), "{} {slot} round {round}: {shapes:?}", theme.id);
        }
    }
}

/// The hatched mountains carry more loose strokes on their shaded sides than the six they stand among.
#[test]
fn the_hatched_mountains_have_more_strokes_in_their_shade() {
    for theme in themes() {
        let strokes = |slot: &str| -> i128 {
            let drawn = drawn(&theme, slot, 1..=12);
            // For each part of a mountain's shade, so that a broad dark side does not count for more.
            let share = |c: &Candidate| {
                let shade = parts(&c.symbol, |role, kind| role == Role::Shade && kind == PartKind::Shade);
                let texture = parts(&c.symbol, |role, kind| role == Role::Ink && kind == PartKind::Shade);
                op(&texture, &shade, BoolOp::Intersection).twice_area() * 1000 / shade.twice_area()
            };
            drawn.iter().map(share).sum()
        };
        let (hatched, others) = (strokes("terrain.mountain.low.hatched"), strokes("terrain.mountain.low.more"));
        assert!(hatched * 10 > others * 12, "{}: {hatched} beside {others}", theme.id);
    }
}

/// The hatched mountains with short shades carry more strokes in the same shade than the six they stand among, and finer ones.
#[test]
fn short_shades_have_more_and_finer_strokes() {
    for theme in themes() {
        // How many strokes there are to a like shade, and how much ink one takes.
        let strokes = |slot: &str| -> [f64; 2] {
            let (mut n, mut ink, mut dark) = (0, 0, 0);
            for c in drawn(&theme, slot, 1..=12) {
                let texture = parts(&c.symbol, |role, kind| role == Role::Ink && kind == PartKind::Shade);
                (n, ink) = (n + texture.polygons().len(), ink + texture.twice_area());
                dark += parts(&c.symbol, |role, kind| role == Role::Shade && kind == PartKind::Shade).twice_area();
            }
            [n as f64 / dark as f64, ink as f64 / n as f64]
        };
        let (hatched, others) = (strokes(SHORT), strokes("terrain.mountain.low.more"));
        assert!(hatched[0] > 1.2 * others[0] && hatched[1] < 0.8 * others[1], "{}: {hatched:?} beside {others:?}", theme.id);
    }
}

/// A short shade is no block (D345): well under half of it is shaded, in several shades with light between them, and near
/// the ground none runs along for more than a small part of the breadth.
#[test]
fn a_short_shade_is_broken_by_light() {
    for theme in themes() {
        for c in drawn(&theme, SHORT, 1..=24) {
            let name = format!("{} seed {}", theme.id, c.seed.0);
            let land = parts(&c.symbol, |role, kind| role == Role::Ground && kind == PartKind::Fill);
            let shade = parts(&c.symbol, |role, kind| role == Role::Shade && kind == PartKind::Shade);
            assert!(shade.twice_area() * 5 < land.twice_area() * 2, "{name}: {} of {}", shade.twice_area(), land.twice_area());
            assert!(shade.polygons().len() > 2, "{name}: {} shades", shade.polygons().len());
            let b = bounds(&land);
            let (wide, high) = (b.max().x - b.min().x, b.max().y - b.min().y);
            let foot = within(&shade, b.min().x, b.max().y - high / 10, b.max().x, b.max().y);
            let longest = pieces(&foot).iter().map(|p| bounds(p).max().x - bounds(p).min().x).max().unwrap_or(0);
            assert!(longest * 10 < wide, "{name}: {longest} along the foot of {wide}");
        }
    }
}

/// A slender conifer is narrower for its height than any of the broad ones, as high as they are, and drawn with less ink.
#[test]
fn slender_conifers_are_narrow_and_light_beside_the_broad_ones() {
    for theme in themes() {
        // Breadth and ink in thousandths of the height and the crown, and the height on the map.
        let measure = |c: &Candidate| {
            let crown = parts(&c.symbol, |role, kind| role == Role::Forest && kind == PartKind::Fill);
            let (b, base) = (bounds(&crown), c.symbol.anchor().y);
            let tall = base - b.min().y;
            let ink = marks(&c.symbol).twice_area() * 1000 / crown.twice_area();
            ((b.max().x - b.min().x) * 1000 / tall, ink, tall * c.symbol.info().default_size / c.symbol.size().x)
        };
        let of = |slot: &str| -> Vec<(i64, i128, i64)> { drawn(&theme, slot, 1..=16).iter().map(measure).collect() };
        let (slender, broad) = (of("tree.conifer.slender"), of("tree.conifer"));
        assert!(slender.iter().map(|m| m.0).max() < broad.iter().map(|m| m.0).min(), "{}: {slender:?} beside {broad:?}", theme.id);
        let mean = |of: &[(i64, i128, i64)]| of.iter().map(|m| m.1).sum::<i128>() / of.len() as i128;
        assert!(mean(&slender) < mean(&broad), "{}: {slender:?} beside {broad:?}", theme.id);
        assert!(slender.iter().map(|m| m.2).min() > broad.iter().map(|m| m.2).min(), "{}: {slender:?} beside {broad:?}", theme.id);
    }
}

/// A bare tree has no leaf, a dry one some, far fewer than a green one.
#[test]
fn withered_trees_have_few_leaves_or_none() {
    for theme in themes() {
        let leaves = |c: &Candidate| parts(&c.symbol, |role, _| matches!(role, Role::Forest | Role::ForestShade | Role::Shade)).twice_area();
        let green: Vec<i128> = drawn(&theme, "tree.broadleaf.open", 1..=12).iter().map(leaves).collect();
        let dry: Vec<i128> = drawn(&theme, "tree.dry", 1..=12).iter().map(leaves).collect();
        // The pencil's second stroke beside a line is no leaf, and slight.
        let bare: Vec<i128> = drawn(&theme, "tree.bare", 1..=12).iter().map(leaves).collect();
        assert!(bare.iter().max().unwrap() * 50 < *dry.iter().min().unwrap(), "{}: {bare:?}, {dry:?}", theme.id);
        assert!(dry.iter().max() < green.iter().min() && dry.iter().sum::<i128>() * 2 < green.iter().sum(), "{}: {dry:?} beside {green:?}", theme.id);
    }
}

/// The compass is seen from above about its middle, with a letter past each of its four points and none between them.
#[test]
fn the_lettered_compass_has_a_letter_at_each_side() {
    for theme in themes() {
        for c in drawn(&theme, "ornament.compass.lettered", 1..=8) {
            let name = format!("{} seed {}", theme.id, c.seed.0);
            let (all, at, w) = (marks(&c.symbol), c.symbol.anchor(), c.symbol.size().x);
            assert!(c.symbol.info().view == View::TopDown && at == GridPoint::new(w / 2, w / 2), "{name}: not about its middle");
            // Boxes past the points' tips, and in the corners between them.
            let (near, far, half) = (w * 39 / 100, w / 2, w / 16);
            let letter = |x: i64, y: i64| {
                let (x0, x1) = if x == 0 { (-half, half) } else { ((x * near).min(x * far), (x * near).max(x * far)) };
                let (y0, y1) = if y == 0 { (-half, half) } else { ((y * near).min(y * far), (y * near).max(y * far)) };
                within(&all, at.x + x0, at.y + y0, at.x + x1, at.y + y1)
            };
            for (x, y) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
                let b = bounds(&letter(x, y));
                assert!(b.max().y - b.min().y > w / 20 && b.max().x - b.min().x > w / 40, "{name}: no letter at {x}, {y}");
            }
            assert!([(-1, -1), (1, -1), (1, 1), (-1, 1)].iter().all(|&(x, y)| letter(x, y).is_empty()), "{name}: something in a corner");
        }
    }
}

/// The corner's ornament is anchored at its corner, lies inside it but for its pen, and is the same along both edges, so that
/// quarter turns make the other three.
#[test]
fn the_corner_ornament_is_the_same_along_both_edges() {
    for theme in themes() {
        for c in ["ornament.corner", "ornament.corner.stepped", "ornament.corner.stepped.double"].iter().flat_map(|slot| drawn(&theme, slot, 1..=12)) {
            let name = format!("{} {} seed {}", theme.id, c.slot, c.seed.0);
            let (all, at) = (parts(&c.symbol, |_, _| true), c.symbol.anchor());
            let b = bounds(&all);
            let (wide, tall) = (b.max().x - at.x, at.y - b.min().y);
            assert!((wide - tall).abs() * 20 < wide && (at.x - b.min().x).max(b.max().y - at.y) * 20 < wide, "{name}: {b:?} about {at:?}");
            let turned: Vec<Vec<GridPoint>> =
                all.rings().map(|r| r.points().iter().map(|p| GridPoint::new(at.x + at.y - p.y, at.y + at.x - p.x)).collect()).collect();
            let turned = MultiPolygon::from_loops(&turned, &Limits::default(), &BooleanBudget::default()).unwrap();
            // The pen's own trembling aside.
            assert!(op(&all, &turned, BoolOp::Intersection).twice_area() * 4 > all.twice_area() * 3, "{name}: its two sides differ");
        }
    }
}

/// A sea monster is an ornament as large as the lettered compass or larger, standing in open water: no ground, sea or box is
/// painted round it, it hides what is behind it only where its body is, and nothing hangs far below its water line. Its four
/// poses are four drawings, none over another by three quarters.
#[test]
fn a_sea_monster_stands_in_open_water_in_four_poses() {
    for theme in themes() {
        let compass = drawn(&theme, "ornament.compass.lettered", 1..=1)[0].symbol.info().default_size;
        for slot in SEA {
            let four = drawn(&theme, slot, 1..=4);
            let mut shapes = Vec::new();
            for c in &four {
                let name = format!("{} {slot} seed {}", theme.id, c.seed.0);
                let (s, at) = (&c.symbol, c.symbol.anchor());
                assert!(s.info().default_size >= compass, "{name}: smaller than the compass");
                assert!(s.parts().iter().all(|p| !matches!(p.role, Role::Ground | Role::Sea)), "{name}: a ground of its own");
                let body = parts(s, |role, kind| role == Role::Paper && kind == PartKind::Fill);
                let b = bounds(&parts(s, |_, _| true));
                let (w, h) = (b.max().x - b.min().x, b.max().y - b.min().y);
                assert!(body.twice_area() * 10 < 2 * i128::from(w) * i128::from(h) * 7, "{name}: as good as a box");
                assert!((b.max().y - at.y) * 10 < w, "{name}: too much of it below the water");
                let moved = |p: &GridPoint| GridPoint::new(p.x - at.x, p.y - at.y);
                let rings: Vec<Vec<GridPoint>> = body.rings().map(|r| r.points().iter().map(moved).collect()).collect();
                shapes.push(MultiPolygon::from_loops(&rings, &Limits::default(), &BooleanBudget::default()).unwrap());
            }
            for (i, a) in shapes.iter().enumerate() {
                for b in &shapes[i + 1..] {
                    let (both, either) = (op(a, b, BoolOp::Intersection).twice_area(), op(a, b, BoolOp::Union).twice_area());
                    assert!(both * 4 < either * 3, "{} {slot}: two poses alike", theme.id);
                }
            }
        }
    }
}

/// Each monster is what it is called: a serpent comes up out of the water in several places and is slender, a leviathan is one
/// great bulk, a kraken's arms stand apart round its head.
#[test]
fn the_sea_monsters_are_a_serpent_a_leviathan_and_a_kraken() {
    for theme in themes() {
        // How many bodies a level line crosses, so many hundredths of the drawing's height above the water, and how much of the
        // drawing's breadth the broadest of them takes.
        let crossed = |c: &Candidate, up: i64| {
            let body = parts(&c.symbol, |role, kind| role == Role::Paper && kind == PartKind::Fill);
            let (b, y) = (bounds(&body), c.symbol.anchor().y);
            let level = y - (y - b.min().y) * up / 100;
            let slice = pieces(&within(&body, b.min().x - 1, level, b.max().x + 1, level + 64));
            let widest = slice.iter().map(|p| bounds(p).max().x - bounds(p).min().x).max().unwrap();
            (slice.len(), widest * 100 / (b.max().x - b.min().x))
        };
        // The serpent where its loops leave the water, the leviathan at its water line, the kraken half way up.
        for (slot, up, least, broad) in [("ornament.sea.serpent", 14, 3, false), ("ornament.sea.leviathan", 5, 1, true), ("ornament.sea.kraken", 50, 3, false)]
        {
            for c in drawn(&theme, slot, 1..=4) {
                let (apart, widest) = crossed(&c, up);
                let name = format!("{} {slot} seed {}", theme.id, c.seed.0);
                assert!(apart >= least, "{name}: {apart} things apart");
                assert!(if broad { widest > 40 } else { widest < 60 }, "{name}: the broadest is {widest} hundredths of it");
            }
        }
    }
}

/// An animal is an ornament larger than a tree, with no ground painted under it, in four poses of which no two are alike; a
/// great landmark is broader or higher than the small temple.
#[test]
fn animals_and_great_landmarks_stand_out_on_the_land_in_four_poses() {
    for theme in themes() {
        // How broad and how high a drawing is on the map.
        let size = |s: &Symbol| {
            let (b, d, w) = (bounds(&parts(s, |_, _| true)), s.info().default_size, s.size().x);
            [(b.max().x - b.min().x) * d / w, (b.max().y - b.min().y) * d / w]
        };
        let tree = drawn(&theme, "tree.broadleaf.open", 1..=8).iter().map(|c| size(&c.symbol)).fold([0, 0], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
        let temple = drawn(&theme, "landmark.temple", 1..=8).iter().map(|c| size(&c.symbol)).fold([0, 0], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
        for slot in LAND {
            let animal = slot.starts_with("ornament.");
            let four = drawn(&theme, slot, 1..=4);
            let shapes: Vec<MultiPolygon> = four.iter().map(|c| parts(&c.symbol, |role, kind| role == Role::Paper && kind == PartKind::Fill)).collect();
            for c in &four {
                let name = format!("{} {slot} seed {}", theme.id, c.seed.0);
                assert!(c.symbol.parts().iter().all(|p| p.role != Role::Ground), "{name}: a ground of its own");
                let ([wide, high], [w, h]) = (size(&c.symbol), if animal { tree } else { temple });
                assert!(wide * high > w * h, "{name}: {wide} by {high}, no larger than {w} by {h}");
            }
            for (i, a) in shapes.iter().enumerate().filter(|_| animal) {
                for b in &shapes[i + 1..] {
                    let (both, either) = (op(a, b, BoolOp::Intersection).twice_area(), op(a, b, BoolOp::Union).twice_area());
                    assert!(both * 5 < either * 4, "{} {slot}: two poses alike", theme.id);
                }
            }
        }
    }
}

/// Each animal is known by what sets it apart: a camel by one hump or two between its rump and its neck, a llama by none, an
/// elk and a stag by the points of their antlers, a penguin by how dark it is.
#[test]
fn an_animal_is_known_by_its_outline() {
    for theme in themes() {
        let all = |slot: &str| drawn(&theme, slot, 1..=4);
        // How many things a level line crosses, so many hundredths of the animal's height up.
        let crossed = |c: &Candidate, up: i64| {
            let body = parts(&c.symbol, |role, kind| role == Role::Paper && kind == PartKind::Fill);
            let b = bounds(&body);
            let level = b.max().y - (b.max().y - b.min().y) * up / 100;
            pieces(&within(&body, b.min().x - 1, level, b.max().x + 1, level + 48)).len()
        };
        let (camel, llama) = (all("ornament.land.camel"), all("ornament.land.llama"));
        // Its neck and a hump, or two.
        assert_eq!([crossed(&camel[0], 78), crossed(&camel[1], 78)], [2, 3], "{}: the camels' humps", theme.id);
        assert_eq!([crossed(&llama[0], 70), crossed(&llama[2], 60)], [1, 1], "{}: a llama has a hump", theme.id);
        // But for the elk grazing, whose antlers lie before its breast.
        for c in [all("ornament.land.elk"), all("ornament.land.stag")].concat().iter().filter(|c| !(c.slot == "ornament.land.elk" && c.seed.0 == 2)) {
            let points = (60..99).map(|up| crossed(c, up)).max().unwrap();
            assert!(points >= 3, "{} {} seed {}: {points} points to its antlers", theme.id, c.slot, c.seed.0);
        }
        let dark = |c: &Candidate| {
            let ink =
                parts(&c.symbol, |role, kind| matches!(role, Role::Ink | Role::Settlement) && kind != PartKind::Fill && kind != PartKind::Shade).twice_area();
            ink * 1000 / parts(&c.symbol, |_, _| true).twice_area()
        };
        let lightest = all("ornament.land.penguin").iter().map(dark).min().unwrap();
        for slot in LAND.into_iter().filter(|slot| slot.starts_with("ornament.") && !slot.ends_with("penguin")) {
            assert!(all(slot).iter().map(dark).max().unwrap() < lightest, "{} {slot}: as dark as a penguin", theme.id);
        }
    }
}

/// A settlement of houses close together is as many houses as its slot says, each clear of the others, larger than the clustered
/// ones, and nearer to one another than loose ones: they take more of the place they fill.
#[test]
fn close_houses_are_each_seen_whole_and_stand_nearer_than_loose_ones() {
    for theme in themes() {
        let wide = |p: &MultiPolygon| bounds(p).max().x - bounds(p).min().x;
        let houses = |c: &Candidate| pieces(&parts(&c.symbol, |_, _| true));
        // How much of the box round them they cover, per mille.
        let taken = |all: &[MultiPolygon]| {
            let whole = all.iter().map(bounds).reduce(|a, b| a.union(b)).unwrap();
            let area = 2 * i128::from(whole.max().x - whole.min().x) * i128::from(whole.max().y - whole.min().y);
            all.iter().map(MultiPolygon::twice_area).sum::<i128>() * 1000 / area
        };
        for (slot, loose) in [("settlement.village.close", LOOSE[1]), ("settlement.town.close", LOOSE[2])] {
            let count = theme.slot(slot).unwrap().params().unwrap()["shape"]["count"].clone();
            let [few, many] = [0, 1].map(|k| count[k].as_integer().unwrap() as usize);
            let scattered = drawn(&theme, loose, 1..=16).iter().map(|c| taken(&houses(c))).max().unwrap();
            // The clustered ones standing apart, for the others of them hide each other.
            let clustered = drawn(&theme, &slot.replace("close", "clustered"), 1..=16).iter().map(|c| houses(c).iter().map(wide).min().unwrap()).max().unwrap();
            for c in drawn(&theme, slot, 1..=48) {
                let (name, all) = (format!("{} {slot} seed {}", theme.id, c.seed.0), houses(&c));
                assert!((few..=many).contains(&all.len()), "{name}: {} things lie apart, not {few} to {many} houses", all.len());
                assert!(all.iter().map(wide).min().unwrap() > clustered, "{name}: a house no larger than the clustered ones, {clustered}");
                assert!(taken(&all) > scattered, "{name}: {} per mille taken, as loose as {scattered}", taken(&all));
            }
        }
    }
}

/// The plain star is black through and through, longer from north to south than across, and has a letter past each long point and
/// nothing else: no ring, no lines.
#[test]
fn the_plain_star_is_solid_and_long_from_north_to_south() {
    for theme in themes() {
        for c in drawn(&theme, "ornament.compass.star", 1..=8) {
            let name = format!("{} seed {}", theme.id, c.seed.0);
            let (all, at) = (parts(&c.symbol, |_, _| true), c.symbol.anchor());
            let mut things = pieces(&all);
            things.sort_by_key(|p| std::cmp::Reverse(p.twice_area()));
            let (star, letters) = things.split_first().unwrap();
            let b = bounds(star);
            assert!(c.symbol.info().view == View::TopDown && covers(star, at) && star.polygons()[0].holes().is_empty(), "{name}: not solid");
            assert!((b.max().y - b.min().y) * 5 > (b.max().x - b.min().x) * 7, "{name}: {b:?} is no longer than broad");
            // One past each end of it: above, below, left and right.
            let past = |of: &dyn Fn(GridRect) -> bool| letters.iter().filter(|p| of(bounds(p))).count();
            let sides =
                [past(&|l| l.max().y < b.min().y), past(&|l| l.min().y > b.max().y), past(&|l| l.max().x < b.min().x), past(&|l| l.min().x > b.max().x)];
            assert!(sides == [1; 4] && letters.len() == 4, "{name}: {sides:?} of {} letters", letters.len());
        }
    }
}

/// The stepped corners of the one slot run on in one line, as a plain frame does, those of the other in a broad line and a fine one
/// inside it, as a double frame does.
#[test]
fn stepped_corners_go_with_a_frame_of_one_line_or_of_two() {
    for theme in themes() {
        for (slot, double) in [("ornament.corner.stepped", false), ("ornament.corner.stepped.double", true)] {
            for c in generators::generate(&theme, Some(slot), &theme.seeds_of(theme.slot(slot).unwrap())).unwrap() {
                let (all, at) = (parts(&c.symbol, |_, _| true), c.symbol.anchor());
                let (far, b) = (bounds(&all).max().x - at.x, bounds(&all));
                let lines = pieces(&within(&all, at.x + far * 90 / 100, b.min().y - 1, at.x + far * 91 / 100, b.max().y + 1));
                assert_eq!(lines.len(), 1 + usize::from(double), "{} {slot} seed {}", theme.id, c.seed.0);
                if double {
                    let mut thick: Vec<i64> = lines.iter().map(|l| bounds(l).max().y - bounds(l).min().y).collect();
                    thick.sort_unstable();
                    assert!(thick[0] * 3 < thick[1] * 2, "{} seed {}: {thick:?}", theme.id, c.seed.0);
                }
            }
        }
    }
}

/// The mountains in a fine line are drawn with far less ink than the hatched ones, and less of them lies in shade.
#[test]
fn fine_mountains_are_lighter_than_the_hatched_ones() {
    for theme in themes() {
        // Ink and shade, per mille of the mountains' ground.
        let measure = |slot: &str| {
            let all = drawn(&theme, slot, 1..=12);
            let sum = |which: fn(Role, PartKind) -> bool| all.iter().map(|c| parts(&c.symbol, which).twice_area()).sum::<i128>();
            let ground = sum(|role, kind| role == Role::Ground && kind == PartKind::Fill);
            [sum(|role, _| role == Role::Ink) * 1000 / ground, sum(|role, kind| role == Role::Shade && kind == PartKind::Shade) * 1000 / ground]
        };
        let (fine, hatched) = (measure("terrain.mountain.low.fine"), measure("terrain.mountain.low.hatched"));
        assert!(fine[0] * 3 < hatched[0] * 2 && fine[1] * 3 < hatched[1] * 2, "{}: {fine:?} beside {hatched:?}", theme.id);
    }
}

/// A dam is one wall from side to side; arches let the ground be seen between their piers; a keep is higher for its breadth than any
/// castle and higher on the map; a pine carries its needles in the upper half of its height and flatter than broad, on a bare trunk.
#[test]
fn a_dam_closes_its_valley_arches_are_open_a_keep_towers_and_a_pine_is_bare_below() {
    for theme in themes() {
        let body = |c: &Candidate| parts(&c.symbol, |role, kind| role == Role::Paper && kind == PartKind::Fill);
        let level = |c: &Candidate, up: i64| {
            let (body, y) = (body(c), c.symbol.anchor().y);
            let b = bounds(&body);
            let at = y - (y - b.min().y) * up / 100;
            pieces(&within(&body, b.min().x - 1, at, b.max().x + 1, at + 48))
        };
        for c in drawn(&theme, "landmark.dam", 1..=8) {
            let wall = level(&c, 40);
            let (b, whole) = (bounds(&wall[0]), bounds(&body(&c)));
            let wide = |b: GridRect| b.max().x - b.min().x;
            assert!(wall.len() == 1 && wide(b) * 10 > wide(whole) * 8, "{} dam seed {}: {} pieces", theme.id, c.seed.0, wall.len());
        }
        for c in drawn(&theme, "landmark.arches", 1..=8) {
            let piers = level(&c, 25).len();
            assert!(piers >= 4, "{} arches seed {}: {piers} piers", theme.id, c.seed.0);
        }
        // Breadth for height per mille, and height on the map.
        let size = |c: &Candidate| {
            let (b, s) = (bounds(&parts(&c.symbol, |_, _| true)), &c.symbol);
            let (w, h) = (b.max().x - b.min().x, b.max().y - b.min().y);
            (w * 1000 / h, h * s.info().default_size / s.size().x)
        };
        let castles: Vec<(i64, i64)> = drawn(&theme, "landmark.castle", 1..=8).iter().map(size).collect();
        for c in drawn(&theme, "landmark.keep", 1..=8) {
            let (slim, tall) = size(&c);
            assert!(castles.iter().all(|k| slim < k.0 && tall > k.1), "{} keep seed {}: {slim}, {tall} beside {castles:?}", theme.id, c.seed.0);
        }
        for c in drawn(&theme, "tree.pine", 1..=16) {
            let crown = bounds(&parts(&c.symbol, |role, kind| role == Role::Forest && kind == PartKind::Fill));
            let base = c.symbol.anchor().y;
            let (tall, deep) = (base - crown.min().y, crown.max().y - crown.min().y);
            assert!(deep * 2 < tall && deep < crown.max().x - crown.min().x, "{} pine seed {}: {crown:?} above {base}", theme.id, c.seed.0);
        }
    }
}

/// `theme`'s slot with its `shape` (and, given one, its box) changed, drawn at `seeds`, or the refusal.
fn altered(theme: &Theme, slot: &str, shape: &str, placed: &str, seeds: std::ops::RangeInclusive<u64>) -> Result<Vec<Symbol>, packtool::Error> {
    let slot = theme.slot(slot).unwrap();
    let mut params = slot.params().unwrap();
    // As the theme gives them to its generator.
    params.insert("slot".into(), toml::Value::String(slot.id.to_string()));
    for (key, given) in [("shape", shape), ("placed", placed)] {
        let into = params.get_mut(key).unwrap().as_table_mut().unwrap();
        into.extend(given.parse::<toml::Table>().unwrap());
    }
    seeds.map(|s| slot.generator.run(&params, Seed(s))).collect()
}

/// Whatever numbers a field is given, it is refused, or its furrows stay inside the box and apart from each other: tall
/// narrow boxes, flat ones, few furrows and many, light strokes and heavy, one piece and two.
#[test]
fn a_field_is_refused_or_its_furrows_stay_in_the_box_and_apart() {
    for theme in themes() {
        let (mut refused, mut taken) = (0, 0);
        for (w, h) in [(1024, 65536), (6144, 16384), (12288, 5120), (16384, 3072), (24576, 12288)] {
            for (n, size) in [3, 5, 8, 11, 14].into_iter().flat_map(|n| [32.0, 90.0, 180.0, 320.0].map(|s| (n, s))) {
                for (width, height) in [(0.6, 0.5), (0.85, 0.8), (0.95, 0.95)] {
                    for extra in [0.0, 1.0] {
                        let name = format!("{} {w}x{h}, {n} furrows of {size} in {width} by {height}, extra {extra}", theme.id);
                        let shape = format!(
                            "count = [{n}, {n}]\nsize = [{size:?}, {size:?}]\nwidth = [{width}, {width}]\nheight = [{height}, {height}]\nextra = {extra:?}"
                        );
                        let placed = format!("size = [{w}, {h}]\nbase_y = {}\nfootprint = {}", h - h / 10, h / 10);
                        let Ok(drawn) = altered(&theme, "terrain.field", &shape, &placed, 1..=6) else {
                            refused += 1;
                            continue;
                        };
                        taken += 1;
                        for symbol in drawn {
                            let ink = marks(&symbol);
                            let b = bounds(&ink);
                            assert!(b.min().x > 0 && b.max().x < w && b.min().y > 0 && b.max().y < h, "{name}: cut by its box: {b:?}");
                            let furrows = ink.polygons().len();
                            // Of two pieces, the first has four at least or its share of them, the second three fifths.
                            let least = if extra > 0.0 { (n * 56 / 100).max(4) + (n * 3 / 5).max(4) } else { n };
                            assert!(furrows >= least, "{name}: {furrows} furrows, fewer than {least}: some have run together");
                        }
                    }
                }
            }
        }
        assert!(refused > 0 && taken > 40, "{}: {refused} refused, {taken} taken", theme.id);
    }
}

/// Whatever numbers a mountain is given, it is refused, or every one of its shapes stays clear of the box's edges: slim boxes
/// and flat ones, rooms of one height and of many, up to the box's own height.
#[test]
fn a_mountain_is_refused_or_stays_clear_of_its_box() {
    for theme in themes() {
        let (mut refused, mut taken) = (0, 0);
        for (w, h, base) in [
            (8192, 65536, 60000),
            (8192, 8192, 7168),
            (12288, 6144, 5120),
            (16384, 10240, 9216),
            (24576, 10240, 9216),
            (32768, 5120, 4608),
            (65536, 8192, 7168),
        ] {
            for width in [[0.2, 0.3], [0.8, 0.85], [0.9, 0.9], [0.94, 0.95]] {
                for height in [[0.05, 0.9], [0.05, 0.1], [0.3, 0.5], [0.7, 0.88], [0.9, 0.95]] {
                    let name = format!("{} {w}x{h}, {width:?} by {height:?}", theme.id);
                    let shape = format!("size = [32.0, 32.0]\nwidth = {width:?}\nheight = {height:?}");
                    let placed = format!("size = [{w}, {h}]\nbase_y = {base}\nfootprint = {}", (h - base) / 2);
                    for slot in ["terrain.mountain.low.more", "terrain.mountain.low.hatched", SHORT, "terrain.mountain.low.fine"] {
                        let Ok(drawn) = altered(&theme, slot, &shape, &placed, 1..=24) else {
                            refused += 1;
                            continue;
                        };
                        taken += 1;
                        for (k, symbol) in drawn.iter().enumerate() {
                            let b = bounds(&parts(symbol, |_, _| true));
                            assert!(b.min().x > 0 && b.max().x < w && b.min().y > 0 && b.max().y < h, "{name}, {slot} seed {}: cut by its box: {b:?}", k + 1);
                        }
                    }
                }
            }
        }
        assert!(refused > 0 && taken > 20, "{}: {refused} refused, {taken} taken", theme.id);
    }
}

/// The public drawing functions check parameters anyone can build, and refuse a field of no furrows rather than panic.
#[test]
fn the_public_drawing_functions_refuse_a_field_of_no_furrows() {
    use packtool::generators::{ink, pencil};
    let [parchment, pencils] = themes();
    let params = |theme: &Theme| {
        let mut params = theme.slot("terrain.field").unwrap().params().unwrap();
        params.insert("slot".into(), toml::Value::String("terrain.field".into()));
        toml::Value::Table(params)
    };
    let mut inked: ink::vale::Vale = params(&parchment).try_into().unwrap();
    let mut pencilled: pencil::vale::Vale = params(&pencils).try_into().unwrap();
    assert!(ink::vale::generate(&inked, Seed(1)).is_ok() && pencil::vale::vale(&pencilled, Seed(1)).is_ok());
    for shape in [&mut inked.shape, &mut pencilled.shape] {
        (shape.count, shape.extra) = ([0, 0], 0.0);
    }
    assert!(ink::vale::generate(&inked, Seed(1)).is_err() && pencil::vale::vale(&pencilled, Seed(1)).is_err());
}

/// Numbers whose pieces could not fit their box, or that a kind does not take, are refused when a theme file is read.
#[test]
fn a_theme_file_is_refused_at_once_for_a_wrong_vale_parameter() {
    let text = include_str!("../../../themes/parchment/theme.toml");
    assert!(generators::from_file(text.as_bytes()).is_ok());
    let broken = [
        ("more houses than the town has room for", "count = [12, 20]", "count = [12, 24]"),
        ("three arcs to a hill", "count = [1, 2], size = [740.0, 920.0]", "count = [1, 3], size = [740.0, 920.0]"),
        ("a brush too heavy for its hill", "size = [740.0, 920.0]", "size = [740.0, 1400.0]"),
        ("tents that could stand past the box", "size = [2700.0, 3200.0]", "size = [2700.0, 3600.0]"),
        ("a chance past one", "size = [2700.0, 3200.0], extra = 0.4", "size = [2700.0, 3200.0], extra = 1.4"),
        ("more clustered houses than their box has room for", "count = [6, 9], size = [2100.0, 2700.0]", "count = [6, 24], size = [2100.0, 2700.0]"),
        ("letters that would run into the compass's points", "size = [1500.0, 1800.0]", "size = [1500.0, 2400.0]"),
        (
            "a compass off its box's middle",
            "size = [22528, 22528], base_y = 11264, footprint = 10752",
            "size = [22528, 22528], base_y = 12288, footprint = 8192",
        ),
        ("more houses close together than their box has room for", "count = [6, 9], size = [3200.0, 3700.0]", "count = [6, 24], size = [3200.0, 3700.0]"),
        ("a star's letters that would run into its points", "size = [1700.0, 1950.0]", "size = [1700.0, 2400.0]"),
        ("an unknown kind", "kind = \"field\"", "kind = \"orchard\""),
    ];
    for (what, from, to) in broken {
        assert!(text.contains(from), "{what}: the fixture changed nothing");
        assert!(generators::from_file(text.replacen(from, to, 1).as_bytes()).is_err(), "a theme file with {what} reads");
    }
}
