//! Selecting on the map (R5 V2b1, V2b2; C3, C4, C7): hits are what is drawn, the canvas's index
//! and `object.at` answer alike, every object has a keyboard anchor without being drawn, and a shape
//! selects what is drawn wholly inside it, checked against each object's whole drawing.

use super::*;
use fantasymapcraft_base::Quanta;
use fantasymapcraft_derive::{Budget, Item, Work};
use fantasymapcraft_doc::{Align, Bookkeeping, CoreKind, Decoration, Label, LabelAnchor, LabelOverrides, ObjectContent, Payload, RefId, ScaleBar};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_tools::interact::select::{Extents, HitIndex, Inputs, Within, anchor};
use fantasymapcraft_tools::interact::shape::Shape;

const Q: f64 = 1024.0;

pub(crate) fn grid_point(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * Q).round() as i64, (y * Q).round() as i64)
}

/// The topmost object of `core`.
fn top(s: &mut Session, core: &str) -> u64 {
    let r = fantasymapcraft_tools::registry().unwrap();
    call(&r, s, "object.list", json!({ "core": core })).unwrap().value["objects"][0]["id"].as_u64().unwrap()
}

/// What `object.at` lists at (`x`, `y`) within `tolerance` map units, topmost first.
fn at(s: &mut Session, x: f64, y: f64, tolerance: f64) -> Vec<u64> {
    let r = fantasymapcraft_tools::registry().unwrap();
    let out = call(&r, s, "object.at", json!({ "x": x, "y": y, "tolerance_mu": tolerance })).unwrap();
    out.value["objects"].as_array().unwrap().iter().map(|o| o["id"].as_u64().unwrap()).collect()
}

/// The objects of the fixture map.
struct World {
    land: u64,
    tree: u64,
    town: u64,
    river: u64,
    realm: u64,
}

/// A world on paper (its trim clips the map): land from −300 to 300 with a lake (a hole) at
/// 200–260 × 20–80; a tree and a town over it at (−50, −50), each 8 times its size; a river across
/// the land's west; a realm over 150–400 × −100–100, half of it over the sea, the lake in it; and
/// land past the paper's trim at 1100–1200.
fn world() -> (Session, World) {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    call(&r, &mut s, "paper.set", json!({"pack":"development","preset":"plain","seed":5})).unwrap();
    let land = fill(&mut s, json!([[[-300, -300], [300, -300], [300, 300], [-300, 300]], [[200, 20], [200, 80], [260, 80], [260, 20]]]));
    fill(&mut s, json!([[[1100, -50], [1200, -50], [1200, 50], [1100, 50]]]));
    call(&r, &mut s, "symbol.place", json!({"slot":"forest.tree","x":-50,"y":-50,"scale":8,"seed":1})).unwrap();
    let tree = top(&mut s, "world.terrain");
    call(&r, &mut s, "symbol.place", json!({"slot":"settlement.town","x":-50,"y":-50,"scale":8,"seed":1,"core":"world.places"})).unwrap();
    let town = top(&mut s, "world.places");
    let new = |s: &mut Session, name: &str, params: Value| call(&r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let river = new(&mut s, "river.draw", json!({"steps":[[-250,150],[-150,160],[-50,150]],"seed":3}));
    let realm = new(&mut s, "realm.draw", json!({"name":"Eastmarch","colour":"realm_1","rings":[[[150,-100],[400,-100],[400,100],[150,100]]]}));
    (s, World { land, tree, town, river, realm })
}

/// E1.2's ground for V2: a click finds what is drawn there, of any kind, topmost first. Fails if
/// hits are tested on stored shapes rather than what is drawn (the realm over the sea or the lake,
/// the land past the trim), if a clip is not tested (the realm's band at sea, the land past the
/// trim), if the tolerance is ignored or unbounded (the river), if a fill ignores the tolerance
/// (the land's edge), if a consequence is hit (the coast's water line), or if the order is not the
/// layers' (the town, tree and land).
#[test]
fn a_click_hits_the_topmost_drawn_object_of_any_kind() {
    let (mut s, w) = world();
    // A symbol over a forest over land: the town (Places) over the tree (Terrain) over the land.
    assert_eq!(at(&mut s, -50.0, -55.0, 0.0), vec![w.town, w.tree, w.land]);
    // A realm only on its land: over the land it is topmost (Realms is above Land); over the sea,
    // where its shape reaches but nothing of it is drawn, nothing is hit, even on its border's
    // band, which is clipped to its land.
    assert_eq!(at(&mut s, 200.0, 0.0, 0.0), vec![w.realm, w.land]);
    assert!(at(&mut s, 350.0, 0.0, 0.0).is_empty(), "the realm is not drawn over the sea");
    assert!(at(&mut s, 400.0, 0.0, 0.0).is_empty(), "nor is its band, clipped to its land");
    // A lake is not land: no land there, and no realm.
    assert!(at(&mut s, 230.0, 50.0, 0.0).is_empty(), "a lake is not land, and the realm is not drawn on it");
    // Nothing past the paper's trim, though land is stored there.
    assert!(at(&mut s, 1150.0, 0.0, 0.0).is_empty(), "nothing is drawn past the trim");
    // A river within the tolerance: walking south across it from y = 100, the last point before
    // it at tolerance 0 is on it with a map unit of tolerance, and a point 40 map units north is not.
    let on = (0..800).map(|i| 100.0 + 0.25 * f64::from(i)).find(|&y| at(&mut s, -150.0, y, 0.0).contains(&w.river)).unwrap();
    let off = on - 0.25;
    assert!(!at(&mut s, -150.0, off, 0.0).contains(&w.river));
    assert!(at(&mut s, -150.0, off, 1.0).contains(&w.river), "a point just off the river is hit within the tolerance");
    assert!(!at(&mut s, -150.0, off - 40.0, 1.0).contains(&w.river), "a point far off it is not");
    assert_eq!(at(&mut s, -150.0, off - 40.0, 1.0), vec![w.land]);
    // A plain fill within the tolerance: half a map unit outside the land's north edge (y = −300),
    // the land is hit with a map unit of tolerance and not with a quarter.
    assert!(at(&mut s, 0.0, -300.5, 0.0).is_empty(), "outside the land");
    assert!(at(&mut s, 0.0, -300.5, 0.25).is_empty(), "a quarter of a map unit does not reach the land");
    assert_eq!(at(&mut s, 0.0, -300.5, 1.0), vec![w.land], "a map unit does");
    // The coast's water line (1.5 map units offshore in the development look) is drawn, but it is
    // the land's consequence, not the land: on it, nothing is hit.
    assert!(at(&mut s, 0.0, -301.5, 0.0).is_empty(), "the water line is not the land");
}

/// A build given a room keeps to it: it stops, saying how much more it needs at least, or its index holds no more. What it is
/// said to need grows to what suffices, and the index is the one made without a room.
#[test]
fn an_index_built_in_a_room_never_holds_more() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    fill(&mut s, json!([[[-300, -300], [300, -300], [300, 300], [-300, 300]]]));
    for k in 0..60 {
        let at = |v: i64| v * 40 - 200;
        call(&r, &mut s, "symbol.place", json!({"slot":"settlement.town","x":at(k % 10),"y":at(k / 10),"core":"world.places"})).unwrap();
    }
    call(&r, &mut s, "river.draw", json!({"steps":[[-250, -200], [0, 100], [200, -150]]})).unwrap();
    let (inputs, cancel) = (Inputs::of_session(&s).unwrap(), CancelToken::new());
    let area = GridRect::new(grid_point(-300.0, -300.0), grid_point(300.0, 300.0));
    let meter = || Work::new(Budget::default(), &cancel, &NoProgress);
    let (mut room, mut stops) = (1 << 10, 0);
    let index = loop {
        match HitIndex::build(&inputs, area, &mut meter().in_room(room)) {
            Ok(index) => break index,
            Err(fantasymapcraft_derive::DeriveError::OutOfRoom { needed, max }) => {
                assert!(max == room && needed > room, "{needed} in {room}");
                (room, stops) = (needed, stops + 1);
            }
            Err(e) => panic!("{e:?}"),
        }
    };
    assert!(stops > 1 && index.bytes().unwrap() <= room, "{stops}: {:?} in {room}", index.bytes());
    let free = HitIndex::build(&inputs, area, &mut meter()).unwrap();
    assert_eq!((index.bytes(), index.list()), (free.bytes(), free.list()));
}

/// The room `area`'s index of `s` needs, with the index's own bytes: built as if there were all the room in the world.
fn room_needed(s: &fantasymapcraft_engine::Session, area: GridRect) -> (u64, u64) {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress).in_room(u64::MAX);
    let index = HitIndex::build(&Inputs::of_session(s).unwrap(), area, &mut work).unwrap();
    (work.room_needed(), index.bytes().unwrap())
}

/// Room to make an object in is asked for only where it is made: a long river on a hidden layer, or far from the area, asks for
/// none, and one that is drawn asks for much.
#[test]
fn only_what_is_drawn_near_the_area_asks_for_room() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let near = GridRect::new(grid_point(-60.0, -60.0), grid_point(60.0, 60.0));
    // Further than an index is built past its area.
    let away = GridRect::new(grid_point(1960.0, -20.0), grid_point(2000.0, 20.0));
    let mut s = symbol_session();
    fill(&mut s, json!([[[-450, -450], [2050, -450], [2050, 450], [-450, 450]]]));
    let bare = [near, away].map(|area| room_needed(&s, area).0);
    let steps: Vec<_> = (0..40).map(|i| json!([i * 5 - 100, if i % 2 == 0 { -100 } else { 100 }])).collect();
    call(&r, &mut s, "river.draw", json!({ "steps": steps })).unwrap();
    call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[1970, 0], [1990, 0]]})).unwrap();
    let river = room_needed(&s, near).0;
    assert!(river > bare[0] + (1 << 20), "{river} beside {}", bare[0]);
    let far = room_needed(&s, away).0;
    assert!(far < bare[1] + (1 << 20), "{far} beside {}, though a road there looks for rivers to cross", bare[1]);
    call(&r, &mut s, "layer.set_visible", json!({"core":"world.water","on":false})).unwrap();
    let hidden = room_needed(&s, near).0;
    assert!(hidden < bare[0] + (1 << 20), "{hidden} beside {}", bare[0]);
}

/// A road that looks for rivers to cross asks for no room for one that is not shown: on a hidden user layer, in a hidden group, or
/// at no opacity.
#[test]
fn a_road_asks_for_no_room_for_a_river_that_is_not_shown() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let area = GridRect::new(grid_point(-60.0, -60.0), grid_point(60.0, 60.0));
    let mut s = symbol_session();
    fill(&mut s, json!([[[-450, -450], [450, -450], [450, 450], [-450, 450]]]));
    call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[-50, 0], [50, 0]]})).unwrap();
    let bare = room_needed(&s, area).0;
    let mut add = |params| call(&r, &mut s, "layer.add", params).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let group = add(json!({"core":"world.water","name":"Old rivers","group":true}));
    let layer = add(json!({"core":"world.water","parent":group,"name":"Rivers"}));
    let steps: Vec<_> = (0..40).map(|i| json!([i * 5 - 100, if i % 2 == 0 { -100 } else { 100 }])).collect();
    call(&r, &mut s, "river.draw", json!({ "steps": steps, "layer": layer })).unwrap();
    let shown = room_needed(&s, area).0;
    assert!(shown > bare + (1 << 20), "{shown} beside {bare}");
    for (hide, show, value) in [
        ("layer.set_visible", json!({"layer":layer,"on":true}), json!({"layer":layer,"on":false})),
        ("layer.set_visible", json!({"layer":group,"on":true}), json!({"layer":group,"on":false})),
        ("layer.set_opacity", json!({"layer":layer,"opacity":100}), json!({"layer":layer,"opacity":0})),
    ] {
        call(&r, &mut s, hide, value.clone()).unwrap();
        let hidden = room_needed(&s, area).0;
        assert!(hidden < bare + (1 << 20), "{value}: {hidden} beside {bare}");
        call(&r, &mut s, hide, show).unwrap();
        assert!(room_needed(&s, area).0 == shown, "shown again");
    }
}

/// A biome, drawn after all else of its layer, is asked for beside what the index holds by then.
#[test]
fn a_biome_asks_for_its_room_beside_what_is_held() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let area = GridRect::new(grid_point(-500.0, -500.0), grid_point(500.0, 500.0));
    let lands = |s: &mut fantasymapcraft_engine::Session| {
        for k in 0..40 {
            let (x, y) = (k % 8 * 60 - 230, k / 8 * 60 - 60);
            // A comb: a straight back, and teeth along the other side.
            let teeth = (0..100).map(|i| json!([f64::from(x) + 25.0 - f64::from(i) / 2.0, y + if i % 2 == 0 { 25 } else { 5 }]));
            let ring: Vec<_> = [json!([x - 25, y - 15]), json!([x + 25, y - 15])].into_iter().chain(teeth).collect();
            fill(s, json!([ring]));
        }
    };
    let biome = |s: &mut fantasymapcraft_engine::Session| {
        let samples: Vec<_> = (0..60).map(|i| json!({"x": f64::from(i) * 3.0 - 90.0, "y": -150.0, "t_ms": i * 10})).collect();
        let params = json!({"device":"mouse","radius":20,"samples":samples,"colour":"biome_grass","softness":10,"roughness":0.8});
        call(&r, s, "biome.paint", params).unwrap();
    };
    let plain = json!([[[-120, -200], [120, -200], [120, -100], [-120, -100]]]);
    let (mut small, mut large) = (symbol_session(), symbol_session());
    fill(&mut small, plain.clone());
    fill(&mut large, plain);
    lands(&mut large);
    let (_, held) = room_needed(&large, area);
    biome(&mut small);
    biome(&mut large);
    let (alone, beside) = (room_needed(&small, area).0, room_needed(&large, area).0);
    assert!(alone > 2 * held && beside > alone + held / 2, "{alone} for the biome alone, {beside} beside {held} of land");
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress).in_room(beside - 1);
    let short = HitIndex::build(&Inputs::of_session(&large).unwrap(), area, &mut work);
    assert!(matches!(short, Err(fantasymapcraft_derive::DeriveError::OutOfRoom { .. })));
}

/// Finding a name's letters costs the same on a small map and a large one, also where it has a pointer line, which would have to know
/// whether what it points to is shown.
#[test]
fn a_names_letters_are_found_without_looking_at_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(super::label::test_fonts());
    let town = call(&r, &mut s, "symbol.place", json!({"slot":"settlement.town","x":0,"y":0,"seed":1})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let name = json!({"text":"Farmark","size":24,"anchor":{"point":[-300, 0]},"leader":town});
    let name = call(&r, &mut s, "label.add", name).unwrap().value["ids"]["object"].as_u64().unwrap();
    let name = fantasymapcraft_base::ObjectId::from_raw(name).unwrap();
    let cost = |s: &Session| {
        let (map, cancel) = (s.map().unwrap(), CancelToken::new());
        let core = map.layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&name))).unwrap();
        let node = core.nodes.iter().find(|n| n.objects().contains(&name)).unwrap().id;
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let found = fantasymapcraft_tools::interact::select::letters_of(&Inputs::of_session(s).unwrap(), [(core.kind, node, name)], &mut work);
        assert!(found.contains_key(&name));
        work.spent()
    };
    let small = cost(&s);
    let more: Vec<_> = (1..500).map(|i| json!({"x": i % 25 * 10, "y": i / 25 * 10})).collect();
    call(&r, &mut s, "symbol.place", json!({"slot":"settlement.town","x":0,"y":0,"more":more})).unwrap();
    assert_eq!(cost(&s), small);
}

/// Whether the frame cuts a name away is decided by its letters: one whose pointer line alone reaches the map is cut, by the canvas's
/// index and without it alike, and no shape selects it, while its line is hit; and one with its letters inside and its point outside is not.
#[test]
fn a_name_is_cut_by_the_frame_where_its_letters_are() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(packs).with_fonts(super::label::test_fonts());
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
    let town = call(&r, &mut s, "symbol.place", json!({"slot":"settlement.town","x":0,"y":0,"seed":1})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let mut add = |params| call(&r, &mut s, "label.add", params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let outside = add(json!({"text":"Outmark","size":24,"anchor":{"point":[-420, 0]},"leader":town}));
    let inside = add(json!({"text":"Inmark","size":24,"anchor":{"point":[0, 420]},"overrides":{"offset_mu":300}}));
    let said = call(&r, &mut s, "finish.frame", json!({"inset": 200})).unwrap();
    assert_eq!(said.value["names_cut"], 1);
    assert!(said.notices.iter().any(|n| n.english().contains("Outmark")), "{:?}", said.notices);
    let (inputs, cancel) = (Inputs::of_session(&s).unwrap(), CancelToken::new());
    let meter = || Work::new(Budget::default(), &cancel, &NoProgress);
    let ids = [outside, inside].map(|raw| fantasymapcraft_base::ObjectId::from_raw(raw).unwrap());
    let page = s.map().unwrap().meta().extent;
    let index = HitIndex::build(&inputs, page, &mut meter()).unwrap();
    assert_eq!(ids.map(|id| index.cut_away(id)), [Some(true), Some(false)]);
    let cut = fantasymapcraft_tools::interact::select::cut_away(&inputs, &ids.into(), &mut Extents::new(), &mut meter());
    assert_eq!(cut, [ids[0]].into());
    let hits: Vec<_> = index.pick(grid_point(-150.0, 0.0), Quanta(1024), None).unwrap().hits.iter().map(|h| h.object).collect();
    assert_eq!(hits, [ids[0]], "its pointer line is hit");
    let shape = Shape::rect(page, &inputs.map.meta().limits);
    let found = index.within(&inputs, &shape.unwrap(), None, &mut Extents::new(), &mut meter()).unwrap().unwrap();
    let found: Vec<_> = found.inside.iter().map(|h| h.object).collect();
    assert!(found.contains(&ids[1]) && !found.contains(&ids[0]), "{found:?}");
}

/// A name is one thing: wherever one points between its first letter and its last, along a curve too, it is hit, also between the
/// letters and between words, where no ink is.
#[test]
fn a_name_is_hit_between_its_letters_too() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_fonts(super::label::test_fonts());
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
    call(&r, &mut s, "label.add", json!({"text":"River Rill","size":40,"anchor":{"point":[0, -200]}})).unwrap();
    let bent = json!({"text":"Long Lake","size":40,"anchor":{"curve":[[-200, 200], [0, 120], [200, 200]]}});
    call(&r, &mut s, "label.add", bent).unwrap();
    let cancel = CancelToken::new();
    let page = s.map().unwrap().meta().extent;
    let index = HitIndex::build(&Inputs::of_session(&s).unwrap(), page, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let mut inks: Vec<Vec<(GridPoint, bool)>> = Vec::new();
    fn walk(items: &[Item], out: &mut Vec<Vec<(GridPoint, bool)>>) {
        for item in items {
            match item {
                Item::Group { items, .. } => walk(items, out),
                Item::Glyphs { run } => {
                    let mut at: Vec<GridPoint> = run.ink().polygons().iter().map(|p| p.outer().bounds()).map(|b| mid(b.min(), b.max())).collect();
                    at.sort_by_key(|p| p.x);
                    let inside = |p: GridPoint| run.ink().polygons().iter().any(|q| q.outer().bounds().contains(p));
                    out.push(at.windows(2).map(|w| mid(w[0], w[1])).map(|p| (p, inside(p))).collect());
                }
                _ => {}
            }
        }
    }
    walk(index.list().items(), &mut inks);
    assert_eq!(inks.len(), 2);
    for between in inks {
        assert!(between.iter().any(|(_, ink)| !ink), "some lie between letters");
        for (p, _) in between {
            assert_eq!(index.pick(p, Quanta(0), None).unwrap().hits.len(), 1, "{p:?}");
        }
    }
}

fn mid(a: GridPoint, b: GridPoint) -> GridPoint {
    GridPoint::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

/// A click takes what is seen, whatever layer is preferred: of a tree of the preferred layer under a title's panel, or under a name,
/// nothing is seen. Beside them, and under a realm's wash, it is.
#[test]
fn a_thing_hidden_under_another_is_not_preferred() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_fonts(super::label::test_fonts());
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 1024})).unwrap();
    fill(&mut s, json!([[[-900, -900], [900, -900], [900, 900], [-900, 900]]]));
    let mut add = |name: &str, params: Value| call(&r, &mut s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let title = add("finish.title", json!({"text": "The Vale"}));
    let name = add("label.add", json!({"text":"Rill","size":60,"anchor":{"point":[0, 0]}}));
    let realm = add("realm.draw", json!({"name": "Hollin", "colour": "realm_2", "rings": [[[-400, 300], [400, 300], [400, 800], [-400, 800]]]}));
    let place = |s: &mut Session, at: GridPoint| {
        let (x, y) = (at.x as f64 / Q, at.y as f64 / Q);
        let params = json!({"slot":"settlement.town","x":x,"y":y + 60.0,"scale":10,"seed":1,"core":"world.places"});
        call(&r, s, "symbol.place", params).unwrap().value["ids"]["object"].as_u64().unwrap()
    };
    let cancel = CancelToken::new();
    let page = s.map().unwrap().meta().extent;
    let index = |s: &Session| HitIndex::build(&Inputs::of_session(s).unwrap(), page, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let id = |raw: u64| fantasymapcraft_base::ObjectId::from_raw(raw).unwrap();
    let panel = index(&s).boxes_of(|o| o == id(title))[&id(title)];
    let at = [mid(panel.min(), panel.max()), GridPoint::new(0, 0), grid_point(0.0, 550.0)];
    let towns = at.map(|p| place(&mut s, p));
    let places: Vec<_> = s.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().nodes.iter().map(|n| n.id).collect();
    let index = index(&s);
    for ((over, town), at) in [title, name, realm].into_iter().zip(towns).zip(at) {
        let mut seen = 0;
        // Over the town, where it is drawn: what is taken.
        for dx in -8..=8 {
            for dy in -8..=8 {
                let p = GridPoint::new(at.x + dx * 4 * 1024, at.y + dy * 4 * 1024);
                let picked = index.pick(p, Quanta(0), None).unwrap();
                let hit = |id: u64| picked.hits.iter().find(|h| h.object.raw() == id);
                let (Some(top), Some(under)) = (hit(over), hit(town)) else { continue };
                if under.drawn {
                    seen += 1;
                    assert_eq!(top.hides, over != realm);
                    assert_eq!(picked.first_unlocked_in(&places).unwrap().object.raw(), if over == realm { town } else { over }, "{over} at {p:?}");
                }
            }
        }
        assert!(seen > 0, "{over} lies over a town");
    }
}

/// A town in see-through colours of its own hides nothing: the mountain under it is still the preferred layer's own there, in an index made
/// anew and in one made of the one before alike. In its usual colours it is what is taken.
#[test]
fn a_see_through_symbol_does_not_hide_what_is_under_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
    let mut add = |params| call(&r, &mut s, "symbol.place", params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let mountain = add(json!({"slot":"terrain.mountain","x":0,"y":40,"scale":12,"seed":1,"core":"world.terrain"}));
    let town = add(json!({"slot":"settlement.town","x":0,"y":20,"scale":8,"seed":1,"core":"world.places"}));
    let cancel = CancelToken::new();
    let page = s.map().unwrap().meta().extent;
    let meter = || Work::new(Budget::default(), &cancel, &NoProgress);
    let before = HitIndex::build(&Inputs::of_session(&s).unwrap(), page, &mut meter()).unwrap();
    let terrain: Vec<_> = s.map().unwrap().layer(CoreKind::WorldTerrain).unwrap().nodes.iter().map(|n| n.id).collect();
    // What is taken wherever both are drawn.
    let taken = |index: &HitIndex| {
        let mut taken = std::collections::BTreeSet::new();
        for (x, y) in (-30..30).flat_map(|x| (-30..30).map(move |y| (f64::from(x) * 2.0, f64::from(y) * 2.0))) {
            let picked = index.pick(grid_point(x, y), Quanta(0), None).unwrap();
            if [mountain, town].iter().all(|id| picked.hits.iter().any(|h| h.object.raw() == *id && h.drawn)) {
                taken.insert(picked.first_unlocked_in(&terrain).unwrap().object.raw());
            }
        }
        taken
    };
    assert_eq!(taken(&before), [town].into());
    let mut coloured = 0;
    for role in fantasymapcraft_pack::Role::ALL {
        coloured += usize::from(call(&r, &mut s, "object.restyle", json!({"ids":[town],"role":role.as_str(),"colour":"#40302020"})).is_ok());
    }
    assert!(coloured > 0);
    let inputs = Inputs::of_session(&s).unwrap();
    let anew = HitIndex::build(&inputs, page, &mut meter()).unwrap();
    let followed = before.followed(&inputs, &mut meter()).unwrap().expect("only a symbol changed");
    for index in [anew, followed] {
        assert_eq!(taken(&index), [mountain].into());
    }
}

/// What is painted fully transparent draws nothing, so it is not hit: land whose look fills it
/// with `#00800000` is listed neither by the canvas's index nor by `object.at`, while a symbol on
/// it still is; in the opaque look the same land is hit, and that look's index does not serve the
/// transparent one. Fails if a path's paint is not looked at, or the key misses the look.
#[test]
fn a_fill_in_transparent_paint_is_not_hit() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let land = fill(&mut s, json!([[[-100, -100], [100, -100], [100, 100], [-100, 100]]]));
    call(&r, &mut s, "symbol.place", json!({"slot":"settlement.town","x":0,"y":0,"scale":4,"seed":1,"core":"world.places"})).unwrap();
    let town = top(&mut s, "world.places");
    assert_eq!(at(&mut s, 0.0, -2.0, 0.0), vec![town, land], "opaque land is hit");
    let cancel = CancelToken::new();
    let area = GridRect::new(grid_point(-50.0, -50.0), grid_point(50.0, 50.0));
    let opaque = HitIndex::build(&Inputs::of_session(&s).unwrap(), area, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let mut look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let key = fantasymapcraft_pack::StyleKey::new("world.land").unwrap();
    look.styles.get_mut(&key).unwrap().fill = Some(fantasymapcraft_pack::Colour::parse("#00800000").unwrap());
    let mut s = s.with_look(look);
    // Another look is another key, though the view and area are the same.
    assert!(!opaque.serves(&Inputs::of_session(&s).unwrap(), area), "an index drawn in another look does not serve");
    let index = HitIndex::build(&Inputs::of_session(&s).unwrap(), area, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let canvas = |x: f64, y: f64| -> Vec<u64> { index.pick(grid_point(x, y), Quanta(0), None).unwrap().hits.iter().map(|h| h.object.raw()).collect() };
    assert_eq!(canvas(0.0, -2.0), vec![town], "the canvas does not hit transparent land");
    assert_eq!(at(&mut s, 0.0, -2.0, 0.0), vec![town], "nor does object.at");
    assert!(canvas(30.0, 30.0).is_empty() && at(&mut s, 30.0, 30.0, 0.0).is_empty(), "nothing is drawn on transparent land");
}

/// C3 and ruling 9: the canvas's index of an area and `object.at` give the same objects in the same
/// order for the same point, tolerance and inputs, also for a pick near the area's edge that reaches
/// a symbol lying wholly past it. Fails if the index is built over its area alone (the symbol past
/// the edge is missed), or if the two paths differ in how they hit or order.
#[test]
fn the_canvas_index_and_object_at_agree_for_the_same_inputs() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, w) = world();
    // A small town wholly past the area's east edge (x = 50): its box spans 52 to 54.
    call(&r, &mut s, "symbol.place", json!({"slot":"settlement.town","x":53,"y":-50,"seed":2,"core":"world.places"})).unwrap();
    let edge = top(&mut s, "world.places");
    let area = GridRect::new(grid_point(-260.0, -260.0), grid_point(50.0, 260.0));
    let cancel = CancelToken::new();
    let index = {
        let inputs = Inputs::of_session(&s).unwrap();
        HitIndex::build(&inputs, area, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap()
    };
    assert!(index.serves(&Inputs::of_session(&s).unwrap(), area));
    let canvas = |x: f64, y: f64, t: f64| -> Vec<u64> {
        let picked = index.pick(grid_point(x, y), Quanta((t * Q).round() as i64), None).unwrap();
        picked.hits.iter().map(|h| h.object.raw()).collect()
    };
    // Across the edge: at the area's edge, 2 map units from the town's box.
    assert!(canvas(50.0, -50.5, 0.0).iter().all(|&id| id != edge));
    assert_eq!(canvas(50.0, -50.5, 4.0), at(&mut s, 50.0, -50.5, 4.0));
    assert!(canvas(50.0, -50.5, 4.0).contains(&edge), "a pick at the edge reaches the symbol just past it");
    // Everywhere in the area, at every tolerance, both agree; and they find things.
    let mut found = 0;
    for t in [0.0, 0.5, 6.0, 200.0] {
        for y in (-260..260).step_by(26) {
            for x in (-260..=50).step_by(31) {
                let (x, y) = (f64::from(x), f64::from(y) + 0.5);
                let ours = canvas(x, y, t);
                assert_eq!(ours, at(&mut s, x, y, t), "at ({x}, {y}) within {t}");
                found += ours.len();
            }
        }
    }
    assert!(found > 500, "the sweep hits things: {found}");
    let hits = canvas(-50.0, -55.0, 0.0);
    assert_eq!(hits, vec![w.town, w.tree, w.land]);
    // A point outside the area is not the index's to answer.
    assert!(index.pick(grid_point(60.0, 0.0), Quanta(0), None).is_none());
}

/// C7: every object has a keyboard anchor from its payload, inside what it stores, without
/// drawing: labels without fonts (not drawn, so not hit), junctions (never drawn), marks (not drawn
/// without brushes), decorations, fills, lines, realms, symbols and land. Fails if an anchor comes
/// from what is drawn or hit (labels, junctions and marks would have none).
#[test]
fn every_object_has_an_anchor_without_drawing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, _) = world();
    let new = |s: &mut Session, name: &str, params: Value| call(&r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let road = new(&mut s, "route.draw", json!({"class":"road","steps":[[-200,-200],[-100,-100]]}));
    new(&mut s, "route.draw", json!({"class":"road","steps":[[-200,-120],[-150,-150.2]],"ends":{"last":{"route":{"id":road,"reach":1}}}}));
    new(&mut s, "scatter.fill", crate::scatter::forest(json!([[[-280, 200], [-200, 200], [-200, 280], [-280, 280]]]), 3));
    // A mark group (the land past the trim, its kind changed), labels and decorations, stored
    // directly.
    let map = s.map().unwrap().clone();
    let beyond = map
        .objects()
        .iter()
        .find(|o| matches!(o.payload(), Payload::Painted { painted, .. } if painted.outline.bounds().is_some_and(|b| b.min().x > 1000 * 1024)))
        .unwrap()
        .clone();
    let mut marks = beyond.content().clone();
    if let Payload::Painted { kind, .. } = &mut marks.payload {
        *kind = fantasymapcraft_doc::PaintedKind::MarkGroup;
    }
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let label = |anchor| {
        let label = Label {
            text: "Mirewood".into(),
            style: RefId::new("label.region").unwrap(),
            anchor,
            align: Align::default(),
            overrides: LabelOverrides::default(),
            leader: None,
        };
        ObjectContent::new("Mirewood", Payload::Label(label))
    };
    let map = map.with_object(beyond.id(), marks, &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldNames, None, label(LabelAnchor::Point(grid_point(10.0, 10.0))), &mut bk).unwrap();
    let curve = LabelAnchor::Curve(vec![grid_point(-100.0, 50.0), grid_point(-50.0, 60.0), grid_point(0.0, 50.0)]);
    let (map, curved) = map.with_new_object(CoreKind::WorldNames, None, label(curve), &mut bk).unwrap();
    let bar = ScaleBar { at: grid_point(-250.0, 250.0), length_mu: 100.0, divisions: 4, style: RefId::new("bar.plain").unwrap() };
    let (map, _) =
        map.with_new_object(CoreKind::WorldFinish, None, ObjectContent::new("Scale", Payload::Decoration(Decoration::ScaleBar(bar))), &mut bk).unwrap();
    // A key of places (R6 C8): drawn only on a town, reached by its corner wherever it stands.
    let key = fantasymapcraft_doc::PlaceKey { at: grid_point(-250.0, -250.0), style: RefId::new("label.region").unwrap(), title: None, order: Vec::new() };
    let (map, key) =
        map.with_new_object(CoreKind::WorldFinish, None, ObjectContent::new("Key", Payload::Decoration(Decoration::PlaceKey(key))), &mut bk).unwrap();
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::with_map(map, Some(look)).unwrap().with_packs(s.packs().iter().map(|p| (**p).clone()).collect::<Vec<_>>());

    let map = s.map().unwrap().clone();
    let mut kinds = std::collections::BTreeSet::new();
    let mut extents = Extents::new();
    for object in map.objects().iter() {
        let kind = object.payload().kind();
        let point = anchor(&map, object, &mut extents).unwrap_or_else(|| panic!("{kind:?} {} has no anchor", object.id().raw()));
        let extent = extents.extent(object).unwrap();
        assert!(extent.contains(point), "{kind:?}'s anchor {point:?} lies in what it stores, {extent:?}");
        kinds.insert(format!("{kind:?}"));
    }
    for kind in ["Junction", "Label", "PaintedMarks", "PaintedRegion", "Instance", "FillArea", "Line", "Realm", "Decoration"] {
        assert!(kinds.contains(kind), "the map holds {kind}: {kinds:?}");
    }
    assert_eq!(anchor(&map, map.object(key).unwrap(), &mut extents), Some(grid_point(-250.0, -250.0)), "a key by its corner");
    // The curved label has its anchor where nothing is hit for it: it is not drawn without fonts.
    let p = anchor(&map, map.object(curved).unwrap(), &mut extents).unwrap();
    let hits = at(&mut s, p.x as f64 / Q, p.y as f64 / Q, 0.0);
    assert!(!hits.contains(&curved.raw()), "a label is not drawn without fonts, so not hit");
    // The extents cache keeps only what is on the map.
    let before = extents.bytes();
    extents.retain(&fantasymapcraft_doc::Map::new(map.meta().clone(), &mut Bookkeeping::default()).unwrap());
    assert!(extents.bytes() < before);
}

/// What `object.within` selects for `params`: the objects inside, the locked ones and the
/// unchecked ones, by id, topmost first.
fn within(s: &mut Session, params: Value) -> [Vec<u64>; 3] {
    let r = fantasymapcraft_tools::registry().unwrap();
    let out = call(&r, s, "object.within", params).unwrap().value;
    let ids = |key: &str| out[key].as_array().unwrap().iter().map(|o| o["id"].as_u64().unwrap()).collect();
    [ids("objects"), ids("locked"), ids("unchecked")]
}

/// The same through an index of `area`, as the canvas asks it, with a default budget.
pub(crate) fn canvas_within(s: &Session, area: GridRect, shape: &Shape) -> [Vec<u64>; 3] {
    let cancel = CancelToken::new();
    let inputs = Inputs::of_session(s).unwrap();
    let index = HitIndex::build(&inputs, area, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let w = index.within(&inputs, shape, None, &mut Extents::new(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap().unwrap();
    ids_of(&w)
}

fn ids_of(w: &Within) -> [Vec<u64>; 3] {
    [
        w.inside.iter().map(|h| h.object.raw()).collect(),
        w.locked.iter().map(|h| h.object.raw()).collect(),
        w.unchecked.iter().map(|(h, _)| h.object.raw()).collect(),
    ]
}

pub(crate) fn ring_shape(s: &Session, ring: &[[f64; 2]]) -> Shape {
    let points: Vec<GridPoint> = ring.iter().map(|&[x, y]| grid_point(x, y)).collect();
    Shape::ring(&points, &s.map().unwrap().meta().limits).unwrap()
}

fn sorted(mut v: Vec<u64>) -> Vec<u64> {
    v.sort_unstable();
    v
}

/// A session on a world map `half` map units either side, with the development look and packs.
fn wide(half: u32) -> Session {
    let packs = [fantasymapcraft_engine::looks::development_pack().unwrap(), fantasymapcraft_tools::packs::dev_world_pack().unwrap()];
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(packs);
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"world","half_extent_mu":half})).unwrap();
    // This hit-query fixture uses the legacy small-symbol scene.
    let mut settings = s.map().unwrap().settings().clone();
    (settings.content_scale, settings.symbol_scale) = (None, None);
    Session::with_map(s.map().unwrap().with_settings(settings).unwrap(), s.look().cloned()).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone()))
}

/// E1.2: a lasso selects the unlocked objects drawn wholly inside it, and leaves out, naming them,
/// those inside it that are locked or in a locked layer; nothing it encloses only in part. The
/// canvas's index and `object.within` agree. Fails if a locked object is selected, if a
/// part-enclosed object is (the land and the river under the first lasso), or if a clipped
/// object is judged by what it would draw unclipped (the realm, whose shape and border reach over
/// the sea past the second lasso, is drawn only on its land inside it).
#[test]
fn a_lasso_selects_the_unlocked_objects_inside_it_and_no_locked_one() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, w) = world();
    // A second tree beside the first, locked itself; and the town's layer locked.
    call(&r, &mut s, "symbol.place", json!({"slot":"forest.tree","x":-90,"y":-20,"scale":4,"seed":2})).unwrap();
    let locked = top(&mut s, "world.terrain");
    let map = s.map().unwrap().clone();
    let id = fantasymapcraft_base::ObjectId::from_raw(locked).unwrap();
    let mut content = map.object(id).unwrap().content().clone();
    content.locked = true;
    let map = map.with_object(id, content, &mut Bookkeeping::default()).unwrap();
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::with_map(map, Some(look)).unwrap().with_packs(s.packs().iter().map(|p| (**p).clone()).collect::<Vec<_>>());
    call(&r, &mut s, "layer.set_locked", json!({"core":"world.places","on":true})).unwrap();
    // Round the trees and the town, across the land and the river (the river leaves it west of
    // x = -130).
    let lasso = [[-180.0, -140.0], [40.0, -140.0], [60.0, 40.0], [0.0, 170.0], [-120.0, 175.0], [-190.0, 40.0]];
    let picked = within(&mut s, json!({ "ring": lasso }));
    assert_eq!(picked, [vec![w.tree], vec![w.town, locked], vec![]], "the unlocked tree; the town and the locked tree left out");
    let area = GridRect::new(grid_point(-1200.0, -1200.0), grid_point(1200.0, 1200.0));
    assert_eq!(canvas_within(&s, area, &ring_shape(&s, &lasso)), picked, "the canvas agrees");
    let r#out = call(&r, &mut s, "object.within", json!({ "ring": lasso })).unwrap();
    assert!(r#out.notices.iter().any(|n| n.english().contains("2 locked objects")), "the locked ones are named: {:?}", r#out.notices);
    // Round the whole island: the land, the river, the realm (drawn on its land only) and the
    // unlocked tree; never the locked two, nor the land past the trim.
    let island = [[-400.0, -250.0], [-250.0, -400.0], [250.0, -400.0], [400.0, -250.0], [400.0, 250.0], [250.0, 400.0], [-250.0, 400.0], [-400.0, 250.0]];
    let [inside, held, unchecked] = within(&mut s, json!({ "ring": island }));
    assert_eq!(sorted(inside.clone()), sorted(vec![w.land, w.river, w.realm, w.tree]));
    assert_eq!(held, vec![w.town, locked]);
    assert!(unchecked.is_empty());
    assert_eq!(canvas_within(&s, area, &ring_shape(&s, &island)), [inside, held, unchecked], "the canvas agrees");
}

/// C4, ruling 1: a realm whose land lies on two islands far apart is inside a lasso only when
/// both of its parts are, though a list drawn round one island holds only that part. Fails if
/// containment is judged on what the index's list draws (the far island is past its reach).
#[test]
fn a_realm_on_two_distant_islands_is_inside_only_when_both_are() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = wide(8192);
    let near = fill(&mut s, json!([[[0, 0], [200, 0], [200, 200], [0, 200]]]));
    let far = fill(&mut s, json!([[[5000, 0], [5200, 0], [5200, 200], [5000, 200]]]));
    let realm = call(&r, &mut s, "realm.draw", json!({"name":"Two Isles","colour":"realm_2","rings":[[[-50, -50], [5250, -50], [5250, 250], [-50, 250]]]}))
        .unwrap()
        .value["ids"]["object"]
        .as_u64()
        .unwrap();
    // It is drawn on both islands, and not between them.
    assert_eq!(at(&mut s, 100.0, 100.0, 0.0), vec![realm, near]);
    assert_eq!(at(&mut s, 5100.0, 100.0, 0.0), vec![realm, far]);
    assert!(at(&mut s, 2500.0, 100.0, 0.0).is_empty());
    let round_near = [[-100.0, -100.0], [300.0, -100.0], [300.0, 300.0], [-100.0, 300.0]];
    assert_eq!(within(&mut s, json!({ "ring": round_near })), [vec![near], vec![], vec![]], "the far part lies outside");
    let area = GridRect::new(grid_point(-400.0, -400.0), grid_point(600.0, 600.0));
    assert_eq!(canvas_within(&s, area, &ring_shape(&s, &round_near)), [vec![near], vec![], vec![]], "an index round the near island alone agrees");
    let [inside, ..] = within(&mut s, json!({ "box": [-100, -100, 5300, 300] }));
    assert_eq!(sorted(inside), sorted(vec![realm, near, far]), "round both, it is inside");
}

/// Ruling 8: a river is bounded by its meanders, not its steps. One whose meanders reach land far
/// past its straight steps is drawn there, so a lasso round the island it rises on does not hold
/// it. Fails if the whole drawing is built over the steps' extent alone (that land is then not
/// gathered, and the river looks drawn on its island only).
#[test]
fn a_river_whose_meanders_reach_distant_land_is_not_inside_a_lasso_round_its_island() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = wide(8192);
    fill(&mut s, json!([[[-200, -500], [400, -500], [400, 500], [-200, 500]]]));
    // Banks of land along both sides of the steps' line, 150 to 290 map units off it.
    fill(&mut s, json!([[[2000, 150], [4000, 150], [4000, 290], [2000, 290]]]));
    fill(&mut s, json!([[[2000, -290], [4000, -290], [4000, -150], [2000, -150]]]));
    let preset = json!({"amplitude":300,"wavelength":1200,"mouth_width":20,"taper":0.5,"jaggedness":0.2});
    let river = call(&r, &mut s, "river.draw", json!({"steps":[[0, 0], [2000, 0], [4000, 0]],"preset":preset,"seed":4})).unwrap().value["ids"]["object"]
        .as_u64()
        .unwrap();
    // Its meanders are drawn on the far banks.
    let cancel = CancelToken::new();
    let banks = GridRect::new(grid_point(2000.0, -290.0), grid_point(4000.0, 290.0));
    let index = HitIndex::build(&Inputs::of_session(&s).unwrap(), banks, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let on_banks = (2000..4000)
        .step_by(10)
        .flat_map(|x| (150..=290).step_by(10).flat_map(move |y| [(x, y), (x, -y)]))
        .any(|(x, y)| index.pick(grid_point(f64::from(x), f64::from(y)), Quanta(0), None).unwrap().hits.iter().any(|h| h.object.raw() == river));
    assert!(on_banks, "the river is drawn on the far banks");
    let round_island = [[-300.0, -600.0], [500.0, -600.0], [500.0, 600.0], [-300.0, 600.0]];
    let [inside, ..] = within(&mut s, json!({ "ring": round_island }));
    assert!(!inside.contains(&river), "the river reaches past the lasso: {inside:?}");
    let [inside, ..] = within(&mut s, json!({ "box": [-300, -600, 4300, 600] }));
    assert!(inside.contains(&river), "round all of it, it is inside");
}

/// C4: a box selects what the polygon of its corners selects, whichever way round the corners
/// go and whichever corners give the box. Fails if a box takes another path than a polygon (by
/// bounds alone, say), or a ring's direction changes what it holds.
#[test]
fn a_box_and_the_polygon_of_its_corners_select_the_same_objects() {
    let (mut s, _) = world();
    let mut found = 0;
    for [x0, y0, x1, y1] in [[-180.0, -140.0, 60.0, 175.0], [-400.0, -400.0, 400.0, 400.0], [-320.0, -120.0, 410.0, 120.0], [-60.0, -60.0, -40.0, -40.0]] {
        for tolerance in [0.0, 3.0] {
            let boxed = within(&mut s, json!({ "box": [x1, y0, x0, y1], "tolerance_mu": tolerance }));
            let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
            let mut reversed = corners;
            reversed.reverse();
            for ring in [corners, reversed] {
                assert_eq!(within(&mut s, json!({ "ring": ring, "tolerance_mu": tolerance })), boxed, "box {x0} {y0} {x1} {y1} within {tolerance}");
            }
            found += boxed[0].len();
        }
    }
    assert!(found >= 6, "the boxes select things: {found}");
}

/// C4, ruling 10: a candidate whose whole drawing cannot be built within the query's budget is
/// left out and named, while what could be checked is still selected; a cancelled query stops.
/// Fails if such a candidate is selected unchecked, dropped without being named, or takes the
/// others with it.
#[test]
fn a_candidate_that_cannot_be_checked_is_left_out_and_named() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = wide(8192);
    let near = fill(&mut s, json!([[[0, 0], [200, 0], [200, 200], [0, 200]]]));
    // A far island with a long coast, so drawing the realm whole costs far more than the rest.
    let coast: Vec<Value> = (0..600)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(i) / 600.0);
            let r = if i % 2 == 0 { 100.0 } else { 90.0 };
            json!([5100.0 + r * cos, 100.0 + r * sin])
        })
        .collect();
    let far = fill(&mut s, json!([coast]));
    let realm = call(&r, &mut s, "realm.draw", json!({"name":"Two Isles","colour":"realm_2","rings":[[[-50, -50], [5250, -50], [5250, 250], [-50, 250]]]}))
        .unwrap()
        .value["ids"]["object"]
        .as_u64()
        .unwrap();
    call(&r, &mut s, "symbol.place", json!({"slot":"forest.tree","x":100,"y":100,"scale":4,"seed":1})).unwrap();
    let tree = top(&mut s, "world.terrain");
    let area = GridRect::new(grid_point(-100.0, -100.0), grid_point(5300.0, 300.0));
    let shape = Shape::rect(area, &s.map().unwrap().meta().limits).unwrap();
    let cancel = CancelToken::new();
    let inputs = Inputs::of_session(&s).unwrap();
    let index = HitIndex::build(&inputs, area, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let run = |budget: u64, layers: Option<&[fantasymapcraft_doc::LayerId]>, cancel: &CancelToken| {
        let mut work = Work::new(Budget::new(budget).unwrap(), cancel, &NoProgress);
        let found = index.within(&inputs, &shape, layers, &mut Extents::new(), &mut work);
        (found, work.spent())
    };
    let (whole, full) = run(fantasymapcraft_derive::work::DEFAULT_STEPS, None, &cancel);
    let whole = whole.unwrap().unwrap();
    assert_eq!(sorted(ids_of(&whole)[0].clone()), sorted(vec![realm, tree, near, far]), "with budget enough, the realm is checked and inside");
    // What the rest costs: the same query without the realm's layer.
    let rest: Vec<_> = whole.inside.iter().filter(|h| h.object.raw() != realm).map(|h| h.layer).collect();
    let (_, local) = run(fantasymapcraft_derive::work::DEFAULT_STEPS, Some(&rest), &cancel);
    assert!(full > 2 * local, "drawing the realm whole is the costly part: {full} against {local}");
    let (short, _) = run(local + (full - local) / 4, None, &cancel);
    let short = short.unwrap().unwrap();
    assert_eq!(sorted(ids_of(&short)[0].clone()), sorted(vec![tree, near, far]), "what could be checked is still selected");
    assert_eq!(short.unchecked.len(), 1);
    let (hit, why) = &short.unchecked[0];
    assert_eq!(hit.object.raw(), realm, "the realm is left out and named");
    assert!(why.english().contains("whole drawing"), "with why: {}", why.english());
    cancel.cancel();
    let (stopped, _) = run(fantasymapcraft_derive::work::DEFAULT_STEPS, None, &cancel);
    assert_eq!(stopped, Err(fantasymapcraft_derive::DeriveError::Cancelled), "a cancelled query stops");
}

/// Ruling 8, review round 1: a river's reach bounds its banks as its recipe draws them. Recipe 2
/// moves a bank by its roughness and the inlet's, so a mouth 5,000 map units wide reaches about
/// 5,217 map units off its steps, past its mouth width and the land's margin. Land there is drawn
/// on, so a lasso round the island at the mouth does not hold the river. Fails if the reach is the
/// mouth width alone (that land is not gathered, and the river looks drawn on its island only).
#[test]
fn a_river_whose_rough_mouth_reaches_distant_land_is_not_inside_a_lasso_round_its_island() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = wide(16_384);
    let island = fill(&mut s, json!([[[100, -100], [300, -100], [300, 100], [100, 100]]]));
    // Land under both banks near the mouth, 5,100 to 5,300 map units off the steps.
    fill(&mut s, json!([[[-500, 5100], [3000, 5100], [3000, 5300], [-500, 5300]]]));
    fill(&mut s, json!([[[-500, -5300], [3000, -5300], [3000, -5100], [-500, -5100]]]));
    let preset = json!({"amplitude":0,"wavelength":1000,"mouth_width":5000,"taper":0.5,"jaggedness":1,"irregularity":1});
    let river =
        call(&r, &mut s, "river.draw", json!({"steps":[[0, 0], [10000, 0]],"preset":preset,"seed":1262})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let cancel = CancelToken::new();
    let banks = GridRect::new(grid_point(-500.0, -5300.0), grid_point(3000.0, 5300.0));
    let index = HitIndex::build(&Inputs::of_session(&s).unwrap(), banks, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let on_banks = (-500..3000)
        .step_by(10)
        .flat_map(|x| (5100..=5300).step_by(5).flat_map(move |y| [(x, y), (x, -y)]))
        .any(|(x, y)| index.pick(grid_point(f64::from(x), f64::from(y)), Quanta(0), None).unwrap().hits.iter().any(|h| h.object.raw() == river));
    assert!(on_banks, "the river's rough mouth is drawn on the far land");
    let [inside, ..] = within(&mut s, json!({ "ring": [[0, -300], [400, -300], [400, 300], [0, 300]] }));
    assert_eq!(inside, vec![island], "the river reaches past the lasso");
}

/// Ruling 2, review round 1: a clipped item's bounds only bound what it draws. A realm drawn only
/// on the island inside the lasso is inside it, though its other part's border, round intent over
/// open sea, has bounds meeting the land's bounds (not its land) away from the lasso. Fails if a
/// clipped item whose bounds miss the shape rejects its object unchecked.
#[test]
fn a_realm_whose_border_crosses_no_land_is_inside_a_lasso_round_the_land_it_is_drawn_on() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = wide(8192);
    let near = fill(&mut s, json!([[[0, 0], [100, 0], [100, 100], [0, 100]]]));
    fill(&mut s, json!([[[700, 0], [800, 0], [800, 100], [700, 100]]]));
    let realm = |s: &mut Session, name: &str, rings: Value| {
        call(&r, s, "realm.draw", json!({"name":name,"colour":"realm_1","rings":rings})).unwrap().value["ids"]["object"].as_u64().unwrap()
    };
    let first = json!([[-100, -100], [200, -100], [200, 200], [-100, 200]]);
    let a = realm(&mut s, "A", json!([first, [[500, 0], [600, 0], [600, 100], [500, 100]]]));
    // B, drawn after A over A's first part, draws the borders they share.
    let b = realm(&mut s, "B", json!([first]));
    let [inside, ..] = within(&mut s, json!({ "box": [-10, -10, 110, 110] }));
    assert_eq!(sorted(inside), sorted(vec![near, a, b]));
}

/// An index made of the one before, after symbols were placed, moved, sized and deleted, answers everywhere as one built whole does,
/// and one of a map whose land or names changed is not made so.
#[test]
fn an_index_that_follows_changed_symbols_answers_as_one_built_whole() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    fill(&mut s, json!([[[-300, -300], [300, -300], [300, 300], [-300, 300]]]));
    let mut ids: Vec<u64> =
        (0..12).map(|k| place(&mut s, json!({"slot":"terrain.mountain","x":(k % 4) * 9 - 13,"y":(k / 4) * 7 - 7,"scale":8.0,"seed":k}))).collect();
    call(&r, &mut s, "river.draw", json!({"steps":[[-250, -200], [0, 0], [200, -150]]})).unwrap();
    let cancel = CancelToken::new();
    let area = GridRect::new(grid_point(-100.0, -100.0), grid_point(100.0, 100.0));
    let whole = |s: &fantasymapcraft_engine::Session| {
        HitIndex::build(&Inputs::of_session(s).unwrap(), area, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap()
    };
    let follow = |index: &HitIndex, s: &fantasymapcraft_engine::Session| {
        index.followed(&Inputs::of_session(s).unwrap(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap()
    };
    let mut index = whole(&s);
    let gone = ids.remove(3);
    for (tool, p) in [
        ("object.delete", json!({"ids":[gone]})),
        ("object.move", json!({"ids":[ids[0]],"offset":[11, 5]})),
        ("object.transform", json!({"ids":[ids[1]],"scale_by":1.7,"rotate_by":20})),
        ("symbol.place", json!({"slot":"terrain.hill","x":3,"y":2,"scale":9.0,"seed":2})),
        ("object.set_locked", json!({"ids":[ids[2]],"locked":true})),
    ] {
        call(&r, &mut s, tool, p).unwrap();
        index = follow(&index, &s).unwrap_or_else(|| panic!("{tool}: only a symbol changed"));
        let anew = whole(&s);
        let mut hits = 0;
        for (x, y) in (-40..40).flat_map(|x| (-40..40).map(move |y| (f64::from(x), f64::from(y)))) {
            let pick = |i: &HitIndex| i.pick(grid_point(x, y), Quanta(512), None);
            assert_eq!(pick(&index), pick(&anew), "{tool} at {x}, {y}");
            hits += pick(&anew).map_or(0, |p| p.hits.len());
        }
        assert!(hits > 1000, "{hits}");
    }
    call(&r, &mut s, "label.add", json!({"text":"Vey","style":"names.default","anchor":{"point":[0, 0]}})).unwrap();
    assert!(follow(&index, &s).is_none(), "a name is drawn by more than its place");
}

/// Whether `a` answers as `b` does over the middle of the map: what is under each of many points and how it is outlined; how many
/// objects those points found.
fn answers_alike(a: &HitIndex, b: &HitIndex, after: &str) -> usize {
    let mut found = 0;
    for (x, y) in (-48..48).flat_map(|x| (-48..48).map(move |y| (f64::from(x) * 4.0, f64::from(y) * 4.0))) {
        let pick = |i: &HitIndex| i.pick(grid_point(x, y), Quanta(1024), None);
        let (one, other) = (pick(a), pick(b));
        assert_eq!(one, other, "{after}: at {x}, {y}");
        found += other.map_or(0, |p| p.hits.len());
    }
    let outlined = |i: &HitIndex| {
        let mut all: Vec<(u64, String)> =
            i.outlines_of(|_| Some(fantasymapcraft_tools::interact::overlay::Style::Hover)).iter().map(|(id, o)| (id.raw(), format!("{o:?}"))).collect();
        all.sort();
        all
    };
    assert!(outlined(a) == outlined(b), "{after}: outlined otherwise");
    found
}

/// After any row of edits, over all kinds of objects, by the person and by another program, undone and done again, an index made of the
/// one before answers as one made anew; and where it cannot be made so, it is not. Symbols stand on ground of several colours, some in
/// colours of their own, some of which are transparent.
#[test]
fn after_any_edits_an_index_made_of_the_one_before_is_one_made_anew() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let cancel = CancelToken::new();
    let area = GridRect::new(grid_point(-200.0, -200.0), grid_point(200.0, 200.0));
    let whole = |s: &fantasymapcraft_engine::Session| {
        HitIndex::build(&Inputs::of_session(s).unwrap(), area, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap()
    };
    let (mut followed, mut anew, mut coloured) = (0, 0, 0);
    for seed in 1..=4u64 {
        let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut s = fantasymapcraft_engine::Session::new()
            .with_look(look)
            .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
            .with_fonts(super::label::test_fonts());
        call(&r, &mut s, "map.new", json!({"kind":"world","seed":seed})).unwrap();
        fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
        let along = |n: i32| -> Vec<Value> {
            (0..n).map(|i| json!({"t_ms": f64::from(i) * 8.0, "x": -180.0 + f64::from(i) * 12.0, "y": f64::from(i % 5) * 9.0})).collect()
        };
        call(&r, &mut s, "biome.paint", json!({"colour":"biome_forest","radius":60,"device":"synthetic","samples":along(24)})).unwrap();
        call(&r, &mut s, "river.draw", json!({"steps":[[-250, -120], [0, -40], [240, -150]]})).unwrap();
        call(&r, &mut s, "scatter.fill", json!({"polygon":[[[40, 40], [180, 40], [180, 180], [40, 180]]],"mix":[{"slot":"tree.broadleaf"}],"seed":seed}))
            .unwrap();
        // Some of them transparent where they are filled.
        let mut standing = Vec::new();
        for k in 0..10 {
            let slot = ["terrain.mountain", "terrain.hill", "settlement.town"][k % 3];
            let at = [(k as f64 % 4.0) * 45.0 - 150.0, (k as f64 / 4.0).floor() * 45.0 - 60.0];
            call(&r, &mut s, "symbol.place", json!({"slot":slot,"x":at[0],"y":at[1],"seed":k})).unwrap();
            let id = s.map().unwrap().max_id().unwrap().raw();
            standing.push(id);
            if k % 2 == 0 {
                let main = if k % 3 == 2 { "settlement" } else { "ground" };
                call(&r, &mut s, "object.restyle", json!({"ids":[id],"role":main,"colour":"#3a6b3500"})).unwrap();
            }
        }
        let mut n = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut next = |of: u64| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (n >> 33) % of
        };
        let mut index = whole(&s);
        for turn in 0..26 {
            let symbols: Vec<u64> = s
                .map()
                .unwrap()
                .objects()
                .iter()
                .filter(|o| matches!(o.payload(), Payload::Instance { placement, .. } if !placement.tombstone))
                .map(|o| o.id().raw())
                .collect();
            // One of those put there by hand as often as one of the many trees.
            let by_hand: Vec<u64> = standing.iter().copied().filter(|id| symbols.contains(id)).collect();
            let among = if next(4) > 0 && !by_hand.is_empty() { &by_hand } else { &symbols };
            let one = among[next(among.len() as u64) as usize];
            let (x, y) = (next(300) as f64 - 150.0, next(300) as f64 - 150.0);
            let colour = ["#3a6b3500", "#3a6b35", "#a0502080"][next(3) as usize];
            let role = ["ground", "ink", "ground", "shade"][next(4) as usize];
            let (tool, p) = match next(22) {
                0..3 => ("object.move", json!({"ids":[one],"offset":[x / 4.0, y / 4.0]})),
                3..5 => ("object.transform", json!({"ids":[one],"scale_by":1.3,"rotate_by":15})),
                5..7 => ("symbol.place", json!({"slot":"terrain.mountain","x":x,"y":y,"seed":turn})),
                7..9 => ("object.delete", json!({"ids":[one]})),
                9..12 => ("object.restyle", json!({"ids":[one],"role":role,"colour":colour})),
                12 => ("object.set_locked", json!({"ids":[one],"locked":true})),
                13 => ("object.erase", json!({"path":[[x, y], [x + 30.0, y]],"radius":20,"every_kind":true})),
                14..17 => ("history.undo", json!({})),
                17 => ("history.redo", json!({})),
                18 => ("label.add", json!({"text":"Vey","anchor":{"point":[x, y]}})),
                19 => ("biome.paint", json!({"colour":"biome_desert","radius":40,"device":"synthetic","samples":along(6)})),
                20 => ("route.draw", json!({"class":"road","steps":[[x, y], [y, x], [0, 100]]})),
                _ => ("layer.set_visible", json!({"core":"world.terrain","on":turn % 2 == 0})),
            };
            // What is refused (a role it does not paint, nothing to undo) changes nothing.
            let by = if turn % 3 == 0 { Caller::Mcp } else { Caller::Cli };
            let done = r.invoke(&mut s, tool, p.clone(), &fantasymapcraft_engine::Authority::without_files(by), &cancel, &NoProgress).is_ok();
            coloured += usize::from(done && tool == "object.restyle");
            let fresh = whole(&s);
            let made = index.followed(&Inputs::of_session(&s).unwrap(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
            index = match made {
                Some(made) => {
                    answers_alike(&made, &fresh, &format!("seed {seed}, edit {turn}, {tool} {p}"));
                    followed += 1;
                    made
                }
                None => {
                    anew += 1;
                    fresh
                }
            };
        }
    }
    assert!(followed > 50 && anew > 5 && coloured > 3, "{followed} followed, {anew} made anew, {coloured} coloured");
}

/// A mountain on ground of its own colour melts at its foot into what it stands on, and is drawn in pieces: it is found by its shape all the
/// same, not by its box alone, and outlined so.
#[test]
fn a_mountain_that_melts_into_its_ground_is_found_by_its_shape() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = fantasymapcraft_engine::Session::new()
        .with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
    let mountain = place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0}));
    let index = |s: &fantasymapcraft_engine::Session| {
        let cancel = CancelToken::new();
        let area = GridRect::new(grid_point(-200.0, -200.0), grid_point(200.0, 200.0));
        HitIndex::build(&Inputs::of_session(s).unwrap(), area, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap()
    };
    // Where it is drawn, and where only its box is.
    let found = |i: &HitIndex| {
        let (mut drawn, mut boxed) = (Vec::new(), 0);
        for (x, y) in (-60..60).flat_map(|x| (-90..30).map(move |y| (f64::from(x), f64::from(y)))) {
            let Some(hit) = i.pick(grid_point(x, y), Quanta(0), None).and_then(|p| p.hits.into_iter().find(|h| h.object.raw() == mountain)) else { continue };
            if hit.drawn { drawn.push((x as i64, y as i64)) } else { boxed += 1 }
        }
        (drawn, boxed)
    };
    let plain = found(&index(&s));
    assert!(plain.0.len() > 100 && plain.1 > 100, "{} drawn, {} in its box alone", plain.0.len(), plain.1);
    call(&r, &mut s, "object.restyle", json!({"ids":[mountain],"role":"ground","colour":"#3a6b35"})).unwrap();
    let melting = index(&s);
    assert_eq!(found(&melting), plain);
    let outline = melting.outlines(fantasymapcraft_base::ObjectId::from_raw(mountain).unwrap(), fantasymapcraft_tools::interact::overlay::Style::Hover);
    assert!(outline.iter().all(|o| matches!(o.geom, fantasymapcraft_tools::interact::overlay::Geom::Region(_))), "its shape, not its box");
}
