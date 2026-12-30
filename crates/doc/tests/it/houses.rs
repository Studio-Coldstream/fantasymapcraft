//! Rows of houses along a street (R6 C4), the quarters that fill themselves (C7) and town walls (C5): what is
//! refused, and that nothing of them is left out of the hash or the stored form.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_doc::{
    BackBuildings, Bookkeeping, CoreKind, HouseRow, HouseStyle, Line, LineEnd, LineShape, MapKind, MixItem, ObjectContent, Payload, Quarter, QuarterTrees,
    RouteClass, RouteStyle, StreetHouses, StreetSide, TownWall,
};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};

use crate::{new_map, slot};

pub fn style(seed: u64) -> HouseStyle {
    HouseStyle {
        mix: vec![MixItem { symbol: slot("town.house.small"), weight: 3, style: Default::default() }],
        set_back_mu: 1.0,
        stagger_mu: 0.5,
        gap_mu: [0.5, 6.0],
        yards: 0.25,
        yard_mu: [6.0, 16.0],
        density: 0.75,
        variety: 0.5,
        seed: Seed(seed),
        terraced: false,
    }
}

fn street(houses: Option<StreetHouses>) -> Line {
    let shape = LineShape::Route { class: RouteClass::Street, style: RouteStyle { casing_mu: 14.0, fill_mu: 12.0, dash: None }, curve: None };
    let steps = [(0, 0), (4096, 0), (8192, 0)].map(|(x, y)| GridPoint::new(x, y)).to_vec();
    Line { shape, steps, seed: Seed(4), ends: [LineEnd::Free; 2], junctions: Vec::new(), houses, bridges: None }
}

fn houses() -> StreetHouses {
    StreetHouses { keys: vec![3, 1, 2], rows: vec![HouseRow { side: StreetSide::Left, between: Some([3, 1]), style: style(7) }] }
}

#[test]
fn a_streets_rows_are_in_its_stored_form_and_its_hash_whole() {
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::City, &mut bk);
    let content = |line: Line| ObjectContent::new("Street", Payload::Line(line));
    let (map, id): (_, ObjectId) = map.with_new_object(CoreKind::CityStreets, None, content(street(None)), &mut bk).unwrap();
    let edits: [&dyn Fn(&mut StreetHouses); 16] = [
        &|_| {},
        &|h| h.rows.clear(),
        &|h| h.keys = vec![3, 1, 4],
        &|h| h.rows[0].side = StreetSide::Right,
        &|h| h.rows[0].between = None,
        &|h| h.rows[0].between = Some([3, 2]),
        &|h| h.rows[0].style.mix[0].weight = 4,
        &|h| h.rows[0].style.set_back_mu = 2.0,
        &|h| h.rows[0].style.stagger_mu = 2.0,
        &|h| h.rows[0].style.gap_mu = [0.5, 7.0],
        &|h| h.rows[0].style.yards = 0.5,
        &|h| h.rows[0].style.yard_mu = [5.0, 16.0],
        &|h| h.rows[0].style.density = 0.5,
        &|h| h.rows[0].style.variety = 0.25,
        &|h| h.rows[0].style.seed = Seed(8),
        &|h| h.rows[0].style.terraced = true,
    ];
    let bare = street(None);
    assert!(!serde_json::to_string(&bare).unwrap().contains("houses"), "a street without rows is stored as before them");
    assert!(!serde_json::to_string(&houses()).unwrap().contains("terraced"), "a row that is not terraced is stored as before it (#871)");
    let mut seen = BTreeSet::new();
    for line in std::iter::once(bare).chain(edits.iter().map(|edit| {
        let mut h = houses();
        edit(&mut h);
        street(Some(h))
    })) {
        assert_eq!(serde_json::from_str::<Line>(&serde_json::to_string(&line).unwrap()).unwrap(), line);
        let with = map.with_object(id, content(line.clone()), &mut bk).unwrap();
        assert!(seen.insert(with.semantic_hash()), "its own hash: {line:?}");
    }
}

#[test]
fn keys_and_rows_that_do_not_fit_their_street_are_refused() {
    type Change<'a> = (&'a dyn Fn(&mut StreetHouses), &'a str);
    let bad: [Change<'_>; 8] = [
        (&|h| h.keys = vec![3, 1], "street step keys"),
        (&|h| h.keys = vec![3, 1, 3], "street step keys"),
        (&|h| h.keys = vec![3, 1, 0], "street step keys"),
        (&|h| h.rows[0].between = Some([1, 3]), "street row ends"),
        (&|h| h.rows[0].between = Some([3, 9]), "street row ends"),
        (&|h| h.rows[0].style.mix.clear(), "house kinds"),
        (&|h| h.rows[0].style.gap_mu = [6.0, 0.5], "house gap"),
        (&|h| h.rows[0].style.density = f64::NAN, "house density"),
    ];
    assert!(street(Some(houses())).validate().is_ok());
    for (edit, want) in bad {
        let mut h = houses();
        edit(&mut h);
        let said = format!("{:?}", street(Some(h)).validate());
        assert!(said.contains(want), "{want}: {said}");
    }
}

fn square(at: i64) -> MultiPolygon {
    let limits = Limits::default().with_max_extent_mu(1_040_000).unwrap();
    let ring = Ring::new([(at, 0), (at + 8192, 0), (at + 8192, 8192), (at, 8192)].map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

fn mix(kind: &str) -> Vec<MixItem> {
    vec![MixItem { symbol: slot(kind), weight: 2, style: Default::default() }]
}

fn quarter() -> Quarter {
    Quarter {
        area: square(0),
        style: style(7),
        backs: BackBuildings { mix: mix("town.house.small"), yard_mu: [2.0, 6.0], full: 0.5 },
        trees: QuarterTrees { mix: mix("town.tree"), share: 0.25 },
    }
}

#[test]
fn a_quarter_lies_with_the_buildings_and_all_of_it_is_stored_and_hashed() {
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::City, &mut bk);
    let content = |q: Quarter| ObjectContent::new("Old Town", Payload::Quarter(q));
    for &core in MapKind::City.core_kinds().iter().filter(|&&c| c != CoreKind::CityBuildings) {
        assert!(map.with_new_object(core, None, content(quarter()), &mut bk).is_err(), "{core:?}");
    }
    let (map, id) = map.with_new_object(CoreKind::CityBuildings, None, content(quarter()), &mut bk).unwrap();
    let edits: [&dyn Fn(&mut Quarter); 9] = [
        &|_| {},
        &|q| q.area = square(1024),
        &|q| q.style.density = 0.5,
        &|q| q.backs.mix = mix("town.house.large"),
        &|q| q.backs.yard_mu = [1.0, 6.0],
        &|q| q.backs.yard_mu = [2.0, 7.0],
        &|q| q.backs.full = 0.25,
        &|q| q.trees.mix.clear(),
        &|q| q.trees.share = 0.5,
    ];
    let mut seen = BTreeSet::new();
    for edit in edits {
        let mut q = quarter();
        edit(&mut q);
        assert_eq!(serde_json::from_str::<Quarter>(&serde_json::to_string(&q).unwrap()).unwrap(), q);
        assert!(seen.insert(map.with_object(id, content(q.clone()), &mut bk).unwrap().semantic_hash()), "its own hash: {q:?}");
    }

    let far = Limits::default().max_extent_quanta();
    let bad: [&dyn Fn(&mut Quarter); 7] = [
        &|q| q.area = MultiPolygon::default(),
        &|q| q.area = square(far),
        &|q| q.style.mix.clear(),
        &|q| q.backs.yard_mu = [6.0, 2.0],
        &|q| q.backs.full = 1.5,
        &|q| q.backs.mix[0].weight = 0,
        &|q| q.trees.share = f64::NAN,
    ];
    for (i, edit) in bad.iter().enumerate() {
        let mut q = quarter();
        edit(&mut q);
        assert!(map.with_object(id, content(q), &mut bk).is_err(), "{i}");
    }
}

fn wall() -> TownWall {
    TownWall {
        steps: [(0, 0), (8192, 0), (8192, 8192)].map(|(x, y)| GridPoint::new(x, y)).to_vec(),
        keys: vec![2, 5, 1],
        closed: true,
        width_mu: 4.0,
        spacing_mu: 80.0,
        tower: slot("town.tower"),
        gate: slot("town.gate"),
        body: MultiPolygon::default(),
    }
}

#[test]
fn a_town_wall_lies_in_the_walls_layer_and_all_of_it_is_stored_and_hashed() {
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::City, &mut bk);
    let content = |w: TownWall| ObjectContent::new("Town wall", Payload::Wall(w));
    for &core in MapKind::City.core_kinds().iter().filter(|&&c| c != CoreKind::CityWalls) {
        assert!(map.with_new_object(core, None, content(wall()), &mut bk).is_err(), "{core:?}");
    }
    let (map, id) = map.with_new_object(CoreKind::CityWalls, None, content(wall()), &mut bk).unwrap();
    let edits: [&dyn Fn(&mut TownWall); 9] = [
        &|_| {},
        &|w| w.steps[1] = GridPoint::new(8192, 1024),
        &|w| w.keys = vec![2, 5, 3],
        &|w| w.closed = false,
        &|w| w.width_mu = 5.0,
        &|w| w.spacing_mu = 90.0,
        &|w| w.tower = slot("town.tower.square"),
        &|w| w.gate = slot("town.gate.single"),
        &|w| w.body = square(0),
    ];
    let mut seen = BTreeSet::new();
    for edit in edits {
        let mut w = wall();
        edit(&mut w);
        assert_eq!(serde_json::from_str::<TownWall>(&serde_json::to_string(&w).unwrap()).unwrap(), w);
        assert!(seen.insert(map.with_object(id, content(w.clone()), &mut bk).unwrap().semantic_hash()), "its own hash: {w:?}");
    }

    let far = Limits::default().max_extent_quanta();
    let bad: [&dyn Fn(&mut TownWall); 9] = [
        &|w| {
            w.steps.truncate(1);
            w.keys.truncate(1);
        },
        &|w| w.steps = vec![GridPoint::new(0, 0); 3],
        &|w| {
            w.steps.truncate(2);
            w.keys.truncate(2);
        },
        &|w| w.keys = vec![2, 2, 1],
        &|w| w.keys = vec![0, 5, 1],
        &|w| {
            w.keys.pop();
        },
        &|w| w.width_mu = 0.0,
        &|w| w.spacing_mu = f64::NAN,
        &|w| w.body = square(far),
    ];
    for (i, edit) in bad.iter().enumerate() {
        let mut w = wall();
        edit(&mut w);
        assert!(map.with_object(id, content(w), &mut bk).is_err(), "{i}");
    }
}
