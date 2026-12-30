//! The dress pass (HP-08 acceptance test 7): where its rivers run and its areas lie, that it
//! follows what it is asked, and that it repeats on every target.

use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::{Mu, QUANTA_PER_MU};
use fantasymapcraft_base::{Limits, blake3};
use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
use fantasymapcraft_worldgen::dress::{LONG_CELLS, MAX_AREA_POINTS, MAX_AREA_RINGS, MAX_TOWNS};
use fantasymapcraft_worldgen::names::{Language, NameKind, Namer};
use fantasymapcraft_worldgen::{Dress, DressParams, LandParams, Named, RoadClass, Roads, SettlementSize, dress_land, generate_land};

use crate::{InOrder, Reversed, Threads, area, contains, digest, f, to_loop, to_segment};

/// The dress recipe's recorded output on [`fixed_land`]. If it changes without meaning to, a change
/// moved it or a target computes it differently; a meant change needs a new `DRESS_RECIPE` version.
/// (Recorded again when the input became fixed land: until then it was the land generator's, whose
/// recipe 3 moved it with no change to the dress pass. Recorded again for recipe 2, which adds the
/// settlements and names to what is recorded.) Recipe 3 adds the roads, recorded on their own in
/// [`EXPECTED_ROADS`]: everything else is recipe 2's.
const EXPECTED: &str = "894f3acee3058915d7ee3f7aba227ecf6eca98be384eb6d88580a97d1cf7af52";
/// Recipe 1's record, of the rivers and areas alone, which recipe 2 left as they were: the guard
/// that a later recipe still draws them as recipe 1 did. A record is never made again (the card's
/// "Records"), so this is what "the same as recipe 1" means.
const EXPECTED_V1: &str = "fd9729db6f90178d372c7369f9ef184a6bd44c821923382a10eebfcd4ac2c79a";
/// Recipe 3's roads, on the same land (recorded again, before recipe 3 was merged, when a crossing
/// came to cost more).
const EXPECTED_ROADS: &str = "355b62e54800bc22aa7ca2c73f4014384873f29d45605db6e6c6917cf98d933a";

fn land(seed: u64) -> MultiPolygon {
    generate_land(&LandParams { detail: 2, ..LandParams::default() }, Seed(seed), &Limits::default(), &InOrder).unwrap().land
}

/// Land for the recorded digest, made here rather than by the land generator, so a new land recipe
/// does not move the dress pass's record: two landmasses on the default map, each star-shaped round
/// its centre at 24 directions, its radii drawn from `seed` by integers only, so the same on every
/// target.
fn fixed_land(seed: u64) -> MultiPolygon {
    /// The circle at every 15 degrees, in thousandths.
    const ROUND: [(i64, i64); 24] = [
        (1000, 0),
        (966, 259),
        (866, 500),
        (707, 707),
        (500, 866),
        (259, 966),
        (0, 1000),
        (-259, 966),
        (-500, 866),
        (-707, 707),
        (-866, 500),
        (-966, 259),
        (-1000, 0),
        (-966, -259),
        (-866, -500),
        (-707, -707),
        (-500, -866),
        (-259, -966),
        (0, -1000),
        (259, -966),
        (500, -866),
        (707, -707),
        (866, -500),
        (966, -259),
    ];
    let mut state = seed;
    let mut next = |spread: i64| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as i64 % (2 * spread + 1) - spread
    };
    let q = QUANTA_PER_MU;
    // Centre, radius and how far each direction strays from it, in map units: apart, and inside the map.
    let lands = [((300, 350), 200, 70), ((760, 350), 130, 50)].map(|((x, y), radius, spread)| {
        let points = ROUND.iter().map(|&(dx, dy)| {
            let r = (radius + next(spread)) * q;
            fantasymapcraft_geom::GridPoint::new(x * q + dx * r / 1000, y * q + dy * r / 1000)
        });
        Polygon::new(Ring::new(points.collect::<Vec<_>>(), &Limits::default()).unwrap(), [])
    });
    MultiPolygon::new(lands)
}

fn dress(land: &MultiPolygon, params: &DressParams, seed: u64) -> Dress {
    dress_land(land, params, Seed(seed), &Limits::default(), &InOrder, &mut |_| true).unwrap()
}

/// One cell of the dress grid, in quanta.
fn cell(params: &DressParams) -> f64 {
    params.width.0.max(params.height.0) * QUANTA_PER_MU as f64 / f64::from(LONG_CELLS)
}

fn to_coast(p: (f64, f64), land: &MultiPolygon) -> f64 {
    land.rings().map(|r| to_loop(p, &r.points().iter().map(|&q| f(q)).collect::<Vec<_>>())).fold(f64::INFINITY, f64::min)
}

#[test]
fn rivers_run_from_the_sea_inland_and_tributaries_meet_the_river_they_join() {
    // No settlements, so every note is about the rivers.
    let params = DressParams { towns: 0, ..DressParams::default() };
    let cell = cell(&params);
    let (mut to_sea, mut joining) = (0, 0);
    for seed in 1..=6 {
        let land = land(seed);
        let made = dress(&land, &params, seed);
        for (n, river) in made.rivers.iter().enumerate() {
            let steps: Vec<(f64, f64)> = river.steps.iter().map(|&p| f(p)).collect();
            assert!(steps.len() >= 2 && river.size > 0.0 && river.size <= 1.0);
            for &p in &steps[1..] {
                assert!(contains(&land, p) || to_coast(p, &land) < cell, "seed {seed}: river {n} runs over land");
            }
            let Some(joined) = river.joins else {
                to_sea += 1;
                assert!(!contains(&land, steps[0]) || to_coast(steps[0], &land) < cell, "seed {seed}: river {n} reaches the sea");
                continue;
            };
            joining += 1;
            assert!(joined < n && made.rivers[joined].joins.is_none(), "seed {seed}: river {n} joins a river to the sea, before it");
            let stem = &made.rivers[joined];
            let gap = stem.steps.windows(2).map(|w| to_segment(steps[0], f(w[0]), f(w[1]))).fold(f64::INFINITY, f64::min);
            assert!(gap < 4.0 * cell, "seed {seed}: river {n} starts beside the river it joins, not {} cells off", gap / cell);
            assert!(river.size < stem.size, "seed {seed}: river {n} carries less than the river it joins");
        }
        assert_eq!(!made.notes().is_empty(), made.rivers.iter().filter(|r| r.joins.is_none()).count() < params.rivers as usize);
    }
    assert!(to_sea >= 12 && joining >= 3, "the seeds exercise both: {to_sea} to the sea, {joining} joining");
}

#[test]
fn each_area_lies_on_the_land_and_grows_with_its_share() {
    let seed = 2;
    let land = land(seed);
    let areas = |d: &Dress| [d.mountains.clone(), d.hills.clone(), MultiPolygon::new(d.pines.polygons().iter().chain(d.broadleaves.polygons()).cloned())];
    let bare = dress(&land, &DressParams { rivers: 0, mountains: 0.0, hills: 0.0, forests: 0.0, ..DressParams::default() }, seed);
    assert!(bare.rivers.is_empty() && areas(&bare).iter().all(MultiPolygon::is_empty), "nothing asked for, nothing made");
    for k in 0..3 {
        let params = |share: f64| {
            let mut p = DressParams::default();
            *[&mut p.mountains, &mut p.hills, &mut p.forests][k] = share;
            p
        };
        let (some, more) = (areas(&dress(&land, &params(0.08), seed)), areas(&dress(&land, &params(0.2), seed)));
        assert!(area(&some[k]) > 0.0 && area(&more[k]) > 1.5 * area(&some[k]), "area {k} grows with its share");
        let cell = cell(&params(0.2));
        for p in more[k].rings().flat_map(Ring::points) {
            assert!(contains(&land, f(*p)) || to_coast(f(*p), &land) < 2.0 * cell, "area {k} stays on the land");
        }
    }
}

/// However much is asked for, each area is one `scatter.fill` takes.
#[test]
fn whole_land_under_one_kind_fits_a_fill_and_land_to_the_edge_drains_over_it() {
    let side = |mu: f64| (mu * QUANTA_PER_MU as f64) as i64;
    // As lopsided as a map may be, too.
    for (width, height) in [(1000.0, 700.0), (1600.0, 100.0), (100.0, 1600.0)] {
        let params = DressParams { mountains: 1.0, hills: 1.0, forests: 1.0, rivers: 32, width: Mu(width), height: Mu(height), ..DressParams::default() };
        let corner = |x, y| fantasymapcraft_geom::GridPoint::new(x, y);
        let (w, h) = (side(params.width.0), side(params.height.0));
        let ring = Ring::new([corner(0, 0), corner(w, 0), corner(w, h), corner(0, h)], &Limits::default()).unwrap();
        let whole = MultiPolygon::new([Polygon::new(ring, [])]);
        let made = dress(&whole, &params, 3);
        // The strips are too narrow for a river.
        assert_eq!(made.rivers.is_empty(), width.min(height) < 500.0, "rivers leave over the map's edge");
        for river in &made.rivers {
            assert!(river.steps.iter().all(|p| (0..=w).contains(&p.x) && (0..=h).contains(&p.y)), "and stay on the map");
        }
        for made in [&made, &dress(&whole, &DressParams { mountains: 0.3, hills: 0.3, ..params }, 3)] {
            for region in [&made.mountains, &made.hills, &made.pines, &made.broadleaves] {
                assert!(region.rings().count() <= MAX_AREA_RINGS && region.rings().map(|r| r.points().len()).sum::<usize>() <= MAX_AREA_POINTS);
                assert!(area(region) <= area(&whole));
            }
        }
    }
}

#[test]
fn the_dress_recipe_matches_its_recorded_digest_whatever_the_workers() {
    let params = DressParams { rivers: 12, ..DressParams::default() };
    let (mut bytes, mut v1, mut roads) = (String::new(), String::new(), String::new());
    for seed in 1..=3 {
        let land = fixed_land(seed);
        let made = dress(&land, &params, seed);
        assert!(made.rivers.iter().any(|r| r.joins.is_some()) && !made.mountains.is_empty(), "seed {seed}: the land is dressed");
        for other in [
            dress_land(&land, &params, Seed(seed), &Limits::default(), &Reversed, &mut |_| true).unwrap(),
            dress_land(&land, &params, Seed(seed), &Limits::default(), &Threads(4), &mut |_| true).unwrap(),
        ] {
            assert_eq!(made, other, "the workers change nothing");
        }
        assert_ne!(made, dress(&land, &params, seed + 100), "the seed does");
        let mut drawn = String::new();
        for r in &made.rivers {
            drawn += &format!("{:?} {:?} {:?}", r.steps, r.size.to_bits(), r.joins);
        }
        drawn += &digest(&[&made.mountains, &made.hills, &made.pines, &made.broadleaves]);
        v1 += &drawn;
        bytes += &drawn;
        bytes += &format!("{:?} {:?}", made.settlements, made.names);
        assert!(!made.roads.is_empty(), "seed {seed}: roads are laid");
        roads += &format!("{:?} {} {}", made.roads, made.crossings, made.roads_cut);
    }
    let hex = |s: &str| blake3::hash(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hex(&v1), EXPECTED_V1, "the dress pass's rivers and areas changed from recipe 1's");
    assert_eq!(hex(&bytes), EXPECTED, "the dress pass's output changed");
    assert_eq!(hex(&roads), EXPECTED_ROADS, "the dress pass's roads changed");
}

#[test]
fn parameters_out_of_bounds_are_refused_and_no_land_gives_nothing() {
    let ok = DressParams::default();
    for bad in [
        DressParams { rivers: 33, ..ok },
        DressParams { mountains: -0.1, ..ok },
        DressParams { hills: f64::NAN, ..ok },
        DressParams { forests: 1.1, ..ok },
        DressParams { towns: MAX_TOWNS + 1, ..ok },
        DressParams { width: Mu(f64::INFINITY), ..ok },
        DressParams { width: Mu(16.0), height: Mu(1000.0), ..ok },
    ] {
        assert!(dress_land(&land(1), &bad, Seed(1), &Limits::default(), &InOrder, &mut |_| true).is_err(), "{bad:?} is refused");
    }
    let made = dress(&MultiPolygon::empty(), &ok, 1);
    assert!(made.rivers.is_empty() && made.mountains.is_empty() && !made.notes().is_empty());
}

/// How far `p` is from the nearest river, in quanta.
fn to_river(p: (f64, f64), made: &Dress) -> f64 {
    made.rivers.iter().flat_map(|r| r.steps.windows(2).map(|w| to_segment(p, f(w[0]), f(w[1])))).fold(f64::INFINITY, f64::min)
}

#[test]
fn settlements_stand_on_open_land_apart_and_by_water_more_often_than_the_land_is() {
    let params = DressParams { towns: 30, ..DressParams::default() };
    let cell = cell(&params);
    let by_water = |p: (f64, f64), land: &MultiPolygon, made: &Dress| to_coast(p, land).min(to_river(p, made)) < 4.0 * cell;
    let (mut near, mut placed, mut land_near, mut land_cells) = (0usize, 0usize, 0usize, 0usize);
    for seed in 1..=4 {
        let land = land(seed);
        let made = dress(&land, &params, seed);
        assert!(made.settlements.len() >= 10, "seed {seed}: most of those asked for are placed, not {}", made.settlements.len());
        for (n, s) in made.settlements.iter().enumerate() {
            let p = f(s.at);
            assert!(contains(&land, p), "seed {seed}: settlement {n} is on the land");
            assert!(!contains(&made.mountains, p) && !contains(&made.hills, p), "seed {seed}: settlement {n} is on open ground");
            for (m, other) in made.settlements.iter().enumerate().skip(n + 1) {
                let (a, b) = (p, f(other.at));
                let (x, y) = (a.0 - b.0, a.1 - b.1);
                assert!(x * x + y * y > 16.0 * cell * cell, "seed {seed}: settlements {n} and {m} stand apart");
            }
            placed += 1;
            near += usize::from(by_water(p, &land, &made));
        }
        let count = |size| made.settlements.iter().filter(|s| s.size == size).count();
        assert!(count(SettlementSize::City) >= 1 && count(SettlementSize::City) < count(SettlementSize::Village), "seed {seed}: a few cities, more villages");
        // The land itself, on a grid: how much of it is that near water.
        let step = 4.0 * cell;
        for i in 0..(params.width.0 * QUANTA_PER_MU as f64 / step) as i64 {
            for j in 0..(params.height.0 * QUANTA_PER_MU as f64 / step) as i64 {
                let p = (i as f64 * step, j as f64 * step);
                if contains(&land, p) {
                    land_cells += 1;
                    land_near += usize::from(by_water(p, &land, &made));
                }
            }
        }
        assert!(dress(&land, &DressParams { towns: 0, ..params }, seed).settlements.is_empty(), "none asked, none placed");
        let fewer = dress(&land, &DressParams { towns: 8, ..params }, seed).settlements.len();
        assert!(fewer <= 8 && fewer < made.settlements.len(), "seed {seed}: the count follows what is asked");
    }
    let (towns, land) = (near as f64 / placed as f64, land_near as f64 / land_cells as f64);
    assert!(towns > 1.3 * land, "settlements are by water more often ({towns:.2}) than the land is ({land:.2})");
}

#[test]
fn names_are_unique_and_stand_on_what_they_name() {
    let params = DressParams { towns: 20, ..DressParams::default() };
    let cell = cell(&params);
    for seed in 1..=4 {
        let land = land(seed);
        let made = dress(&land, &params, seed);
        let texts: std::collections::BTreeSet<&str> = made.names.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(texts.len(), made.names.len(), "seed {seed}: no two names alike: {:?}", made.names);
        let mut kinds = std::collections::BTreeSet::new();
        for name in &made.names {
            let p = f(name.at);
            match name.named {
                Named::Settlement(n) => assert_eq!(made.settlements[n].at, name.at, "seed {seed}: a settlement's name is at it"),
                Named::River(n) => assert!(to_river(p, &made) < 1.0 && made.rivers[n].joins.is_none(), "seed {seed}: a river's name is on it"),
                Named::Range => assert!(contains(&made.mountains, p) || to_coast(p, &made.mountains) < 2.0 * cell, "seed {seed}: a range's name is on it"),
                Named::Forest => {
                    let woods = MultiPolygon::new(made.pines.polygons().iter().chain(made.broadleaves.polygons()).cloned());
                    assert!(contains(&woods, p) || to_coast(p, &woods) < 2.0 * cell, "seed {seed}: a forest's name is in it");
                }
                Named::Sea | Named::Lake => assert!(!contains(&land, p), "seed {seed}: a water's name is on the water"),
            }
            kinds.insert(match name.named {
                Named::Settlement(_) => Named::Settlement(0),
                Named::River(_) => Named::River(0),
                other => other,
            });
        }
        assert!(kinds.len() >= 4, "seed {seed}: settlements, rivers, ranges or forests and the sea are named: {:?}", made.names);
        assert!(dress(&land, &DressParams { names: None, ..params }, seed).names.is_empty(), "no language, no names");
    }
}

#[test]
fn a_namer_gives_plain_names_none_twice_and_the_same_for_the_same_seed() {
    let kinds = [
        NameKind::City,
        NameKind::Town,
        NameKind::Village,
        NameKind::Harbour,
        NameKind::Ford,
        NameKind::River,
        NameKind::Range,
        NameKind::Forest,
        NameKind::Sea,
        NameKind::Lake,
    ];
    let names = |seed: u64| {
        let mut namer = Namer::new(seed, Language::Plain);
        (0..400).map(|n| namer.name(kinds[n % kinds.len()])).collect::<Vec<_>>()
    };
    let made = names(7);
    let set: std::collections::BTreeSet<&String> = made.iter().collect();
    assert_eq!(set.len(), made.len(), "no name twice");
    assert_eq!(made, names(7), "the same seed, the same names");
    assert_ne!(made, names(8), "another seed, other names");
    for name in &made {
        for word in name.split(' ').filter(|w| !["the", "of"].contains(w)) {
            assert!(word.starts_with(|c: char| c.is_ascii_uppercase()) && word.chars().all(|c| c.is_ascii_alphanumeric()), "{name:?}: plain words");
        }
        // Pronounceable: every word has a vowel, and no five consonants run together ("Heights" has four).
        let consonants = |w: &str| w.to_lowercase().split(|c: char| "aeiouy".contains(c)).map(str::len).max().unwrap_or(0);
        assert!(
            name.split(' ').all(|w| w.chars().all(|c| c.is_ascii_digit()) || (w.to_lowercase().contains(|c: char| "aeiouy".contains(c)) && consonants(w) < 5)),
            "{name:?} is pronounceable"
        );
    }
}

/// D267: each language, at each length and with each share of forms, gives names none twice, the
/// same for the same seed, in plain words; the languages give different names from one seed; longer
/// lengths give longer names (over as many as a map takes); few forms leaves settlements bare and many describes some of them.
#[test]
fn every_name_style_gives_its_own_names_none_twice_and_the_same_for_the_same_seed() {
    use fantasymapcraft_worldgen::names::{NameForms, NameLength, NameStyle};
    let kinds = [
        NameKind::City,
        NameKind::Town,
        NameKind::Village,
        NameKind::Harbour,
        NameKind::Ford,
        NameKind::River,
        NameKind::Range,
        NameKind::Forest,
        NameKind::Sea,
        NameKind::Lake,
    ];
    let settled = |n: usize| n % kinds.len() < 5;
    let names = |seed: u64, style: NameStyle| {
        let mut namer = Namer::styled(seed, style);
        (0..400).map(|n| namer.name(kinds[n % kinds.len()])).collect::<Vec<_>>()
    };
    let letters = |made: &[String]| made.iter().map(|n| n.len()).sum::<usize>();
    for language in Language::ALL {
        let mut by_length = Vec::new();
        for length in [NameLength::Short, NameLength::Medium, NameLength::Long] {
            for forms in [NameForms::Few, NameForms::Some, NameForms::Many] {
                let style = NameStyle { language, length, forms };
                let made = names(7, style);
                let set: std::collections::BTreeSet<&String> = made.iter().collect();
                assert_eq!(set.len(), made.len(), "{style:?}: no name twice");
                assert_eq!(made, names(7, style), "{style:?}: the same seed, the same names");
                assert_ne!(made, names(8, style), "{style:?}: another seed, other names");
                for name in &made {
                    for word in name.split(' ').filter(|w| !["the", "of"].contains(w)) {
                        assert!(
                            word.starts_with(|c: char| c.is_ascii_uppercase()) && word.chars().all(|c| c.is_ascii_alphanumeric()),
                            "{style:?} {name:?}: plain words"
                        );
                        assert!(
                            word.to_lowercase().contains(|c: char| "aeiouy".contains(c)) || word.chars().all(|c| c.is_ascii_digit()),
                            "{style:?} {name:?}: a vowel"
                        );
                    }
                }
                let described = made.iter().enumerate().filter(|&(n, name)| settled(n) && name.contains(' ')).count();
                match forms {
                    NameForms::Few | NameForms::Some => assert_eq!(described, 0, "{style:?}: settlements are one word"),
                    NameForms::Many => assert!(described > 20, "{style:?}: some settlements are described: {described}"),
                }
                // As many as one map takes.
                if forms == NameForms::Few {
                    by_length.push(letters(&made[..60]));
                }
            }
        }
        assert!(by_length.windows(2).all(|w| w[0] < w[1]), "{language:?}: longer settings, longer names: {by_length:?}");
    }
    // One seed, five languages: hardly a name in common.
    let all: Vec<std::collections::BTreeSet<String>> = Language::ALL.iter().map(|&l| names(7, l.into()).into_iter().collect()).collect();
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            assert!(a.intersection(b).count() < 8, "two languages give the same names: {:?}", a.intersection(b).collect::<Vec<_>>());
        }
    }
}

/// The pieces of `roads`' network: each end and step point's piece, by where the roads meet.
fn joined_by_road(made: &Dress) -> std::collections::BTreeMap<(i64, i64), usize> {
    let mut piece: std::collections::BTreeMap<(i64, i64), usize> = std::collections::BTreeMap::new();
    let key = |p: &fantasymapcraft_geom::GridPoint| (p.x, p.y);
    for (n, road) in made.roads.iter().enumerate() {
        let ends = [road.steps.first().unwrap(), road.steps.last().unwrap()];
        // Merge this road's piece with what its ends already belong to.
        let found: Vec<usize> = ends.iter().filter_map(|p| piece.get(&key(p)).copied()).collect();
        let into = found.iter().copied().min().unwrap_or(n);
        for value in piece.values_mut() {
            if found.contains(value) {
                *value = into;
            }
        }
        for p in ends {
            piece.insert(key(p), into);
        }
    }
    piece
}

/// Whether the straight pieces between `steps` lie on `land`, exactly: the first step inside it and
/// no piece meeting its coast, touching included.
fn on_the_land(land: &MultiPolygon, steps: &[fantasymapcraft_geom::GridPoint]) -> bool {
    use fantasymapcraft_geom::GridPoint;
    let cross = |o: GridPoint, p: GridPoint, q: GridPoint| {
        (i128::from(p.x) - i128::from(o.x)) * (i128::from(q.y) - i128::from(o.y)) - (i128::from(p.y) - i128::from(o.y)) * (i128::from(q.x) - i128::from(o.x))
    };
    let between = |o: GridPoint, p: GridPoint, q: GridPoint| q.x >= o.x.min(p.x) && q.x <= o.x.max(p.x) && q.y >= o.y.min(p.y) && q.y <= o.y.max(p.y);
    let meet = |a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint| {
        let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
        (d1.signum() * d2.signum() < 0 && d3.signum() * d4.signum() < 0)
            || (d1 == 0 && between(c, d, a))
            || (d2 == 0 && between(c, d, b))
            || (d3 == 0 && between(a, b, c))
            || (d4 == 0 && between(a, b, d))
    };
    steps.first().is_some_and(|&p| contains(land, f(p))) && steps.windows(2).all(|w| land.rings().flat_map(|r| r.edges()).all(|(c, d)| !meet(w[0], w[1], c, d)))
}

/// #890's review: a strait narrower than a cell, between land whose cells either side are dry, is
/// not crossed: each landmass's roads stay on it, exactly.
#[test]
fn roads_do_not_cross_a_strait_narrower_than_a_cell() {
    let params = DressParams { towns: 30, roads: Roads::Many, ..DressParams::default() };
    let cell = cell(&params);
    let q = QUANTA_PER_MU as f64;
    // Two landmasses either side of a strait a fifth of a cell wide, on a border between cells, so
    // the centres beside it are dry.
    let border = (params.width.0 * q / 2.0 / cell).round() * cell;
    let (half, top, bottom) = (0.1 * cell, 0.2 * params.height.0 * q, 0.8 * params.height.0 * q);
    let square = |x0: f64, x1: f64| {
        let p = |x: f64, y: f64| fantasymapcraft_geom::GridPoint::new(x as i64, y as i64);
        Polygon::new(Ring::new(vec![p(x0, top), p(x1, top), p(x1, bottom), p(x0, bottom)], &Limits::default()).unwrap(), [])
    };
    let land = MultiPolygon::new([square(0.2 * params.width.0 * q, border - half), square(border + half, 0.8 * params.width.0 * q)]);
    let mut crossed = 0;
    for seed in 1..=3 {
        let made = dress(&land, &params, seed);
        assert!(made.roads.len() > 4, "seed {seed}: roads are laid on both sides");
        for (n, road) in made.roads.iter().enumerate() {
            assert!(on_the_land(&land, &road.steps), "seed {seed}: road {n} keeps to its landmass");
            crossed += usize::from(road.steps.iter().any(|p| (p.x as f64) < border) && road.steps.iter().any(|p| (p.x as f64) > border));
        }
    }
    assert_eq!(crossed, 0, "no road crosses the strait");
}

#[test]
fn roads_join_every_settlement_on_its_land_over_dry_ground_and_round_the_mountains() {
    let (mut on_mountains, mut steps, mut mountain_share) = (0usize, 0usize, 0.0);
    for seed in 1..=4 {
        let land = land(seed);
        for roads in [Roads::Few, Roads::Many] {
            let params = DressParams { towns: 30, mountains: 0.2, roads, ..DressParams::default() };
            let made = dress(&land, &params, seed);
            assert!(!made.roads_cut, "seed {seed}: every road is laid");
            assert!(
                made.roads.iter().any(|r| r.class == RoadClass::Trunk) && made.roads.iter().any(|r| r.class == RoadClass::Lane),
                "seed {seed}: trunk roads and lanes"
            );
            for (n, road) in made.roads.iter().enumerate() {
                assert!(road.steps.len() >= 2, "seed {seed}: road {n} has two steps");
                assert!(on_the_land(&land, &road.steps), "seed {seed}: road {n} keeps to the land");
                steps += road.steps.len();
                on_mountains += road.steps.iter().filter(|&&p| contains(&made.mountains, f(p))).count();
            }
            // Every settlement on the same land is on the same network.
            let piece = joined_by_road(&made);
            let island = |p: (f64, f64)| land.polygons().iter().position(|poly| contains(&MultiPolygon::new([poly.clone()]), p));
            for (n, s) in made.settlements.iter().enumerate() {
                for (m, other) in made.settlements.iter().enumerate().skip(n + 1) {
                    if island(f(s.at)) == island(f(other.at)) {
                        let (a, b) = (piece.get(&(s.at.x, s.at.y)), piece.get(&(other.at.x, other.at.y)));
                        assert!(a.is_some() && a == b, "seed {seed} {roads:?}: settlements {n} and {m} are joined by road");
                    }
                }
            }
            mountain_share += area(&made.mountains) / area(&land) / 8.0;
            if roads == Roads::Many {
                let few = dress(&land, &DressParams { roads: Roads::Few, ..params }, seed);
                let length = |d: &Dress| d.roads.iter().flat_map(|r| r.steps.windows(2)).map(|w| to_segment(f(w[0]), f(w[1]), f(w[1]))).sum::<f64>();
                assert!(length(&made) > length(&few), "seed {seed}: many roads are more road than few");
                // No roads: what recipe 2 made, the roads aside.
                let none = dress(&land, &DressParams { roads: Roads::None, ..params }, seed);
                assert!(none.roads.is_empty() && none.crossings == 0);
                assert_eq!(Dress { roads: Vec::new(), crossings: 0, roads_cut: false, ..made.clone() }, none, "seed {seed}: roads move nothing else");
            }
        }
    }
    let share = on_mountains as f64 / steps as f64;
    assert!(share < 0.25 * mountain_share, "roads go round the mountains: {share:.3} of their steps on them, which cover {mountain_share:.3} of the land");
}

#[test]
fn laying_roads_is_charged_and_stops_when_the_meter_says() {
    let land = land(3);
    let params = DressParams { towns: 30, ..DressParams::default() };
    let mut charged = 0u64;
    dress_land(&land, &params, Seed(3), &Limits::default(), &InOrder, &mut |n| {
        charged += n;
        true
    })
    .unwrap();
    assert!(charged > 0, "the searches are charged");
    let stopped = dress_land(&land, &params, Seed(3), &Limits::default(), &InOrder, &mut |_| false);
    assert!(matches!(stopped, Err(fantasymapcraft_worldgen::WorldgenError::Stopped)), "and stop when told");
}

/// #888's review: a settlement too wide for the map is one that cannot be placed; the others are.
#[test]
fn a_settlement_too_wide_for_the_map_is_left_out_and_said() {
    let land = land(2);
    let wide = Mu(5000.0);
    let made = dress(&land, &DressParams { towns: 20, settlement_widths: [wide, Mu(0.0), Mu(0.0)], ..DressParams::default() }, 2);
    assert!(!made.settlements.is_empty() && made.settlements.iter().all(|s| s.size != SettlementSize::City), "the rest are placed, no city");
    assert!(made.notes().iter().any(|n| n.english().contains("no cities were placed")), "and that is said: {:?}", made.notes());
    let none = dress(&land, &DressParams { towns: 0, settlement_widths: [wide; 3], ..DressParams::default() }, 2);
    assert!(none.settlements.is_empty() && none.notes().iter().all(|n| !n.english().contains("symbol")), "none asked, nothing said");
}
