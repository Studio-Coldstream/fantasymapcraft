//! `finish.place_key` and a label's pointer line (R6 C8) through the production registry: a town's
//! places numbered in reading order or the user's, numbered again when one is added and kept through
//! other edits; a label that points to its place.

use super::*;
use fantasymapcraft_doc::Payload;

use crate::facing::{street, town};

fn run(s: &mut Session, tool: &str, p: Value) -> Value {
    call(&fantasymapcraft_tools::registry().unwrap(), s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {:?}", e.error)).value
}

/// Places `slot` at (`x`, `y`) as a building of its own; its id.
fn building(s: &mut Session, slot: &str, x: f64, y: f64) -> u64 {
    run(s, "symbol.place", json!({"slot": slot, "x": x, "y": y}))["ids"]["object"].as_u64().unwrap()
}

/// The key's places, in number order, by id.
fn numbered(s: &Session) -> Vec<u64> {
    let map = s.map().unwrap();
    let key = fantasymapcraft_tools::finish::place_key(map).map(|(_, k)| k.clone()).unwrap();
    fantasymapcraft_tools::finish::numbered(map, &key).0.iter().map(|e| e["id"].as_u64().unwrap()).collect()
}

/// A town of two streets with a church and a tower north, a hall south and a square between, and a
/// plain house; the ids of the church, the tower, the hall, the square and the house.
fn places() -> (Session, [u64; 5]) {
    let mut s = town();
    street(&mut s, "street", json!([[-300, 0], [300, 0]]));
    street(&mut s, "street", json!([[0, -300], [0, 300]]));
    let church = building(&mut s, "town.church", 150.0, -150.0);
    let tower = building(&mut s, "town.tower", -150.0, -160.0);
    let hall = building(&mut s, "town.hall", 100.0, 200.0);
    let square =
        run(&mut s, "surface.draw", json!({"kind": "square", "outline": [[-40, -40], [40, -40], [40, 40], [-40, 40]]}))["ids"]["object"].as_u64().unwrap();
    let house = building(&mut s, "town.house.small", -200.0, 200.0);
    (s, [church, tower, hall, square, house])
}

/// The places are numbered as they are read, a row at a time from the top and left to right in a
/// row; a plain house is not one until it is given a name of its own; another edit leaves the
/// numbers, and a place added is numbered among them.
#[test]
fn a_towns_places_are_numbered_as_they_are_read_and_again_when_one_is_added() {
    let (mut s, [church, tower, hall, square, house]) = places();
    let out = run(&mut s, "finish.place_key", json!({}));
    assert_eq!(numbered(&s), [tower, church, square, hall], "top row left to right, then down; the plain house left out");
    assert_eq!(out["places"].as_array().unwrap().len(), 4);
    assert!(out["places"].as_array().unwrap().iter().all(|e| !e["name"].as_str().unwrap().is_empty()), "each has a name");

    street(&mut s, "street", json!([[-300, 250], [300, 250]]));
    assert_eq!(numbered(&s), [tower, church, square, hall], "another edit keeps the numbers");

    run(&mut s, "object.rename", json!({"id": house, "name": "St.Mary"}));
    let inn = numbered(&s);
    assert!(inn.contains(&house), "a house with a name of its own is a place");
    let named = |s: &Session, id: u64| {
        let map = s.map().unwrap();
        fantasymapcraft_doc::finish::place_name(map, fantasymapcraft_base::ObjectId::from_raw(id).unwrap())
    };
    assert_eq!(named(&s, house), "St.Mary", "a name of its own is kept as it is");
    assert_eq!(named(&s, church), "Church", "one still named after its slot by its slot's last part");
    let mill = building(&mut s, "town.tower", 0.0, -155.0);
    let now = numbered(&s);
    let at = |id| now.iter().position(|&n| n == id).unwrap();
    assert!(at(tower) < at(mill) && at(mill) < at(church), "a place added in the top row is numbered between its neighbours");
    assert_eq!(now.len(), inn.len() + 1);
}

/// An order of the user's numbers those places first and the rest as they are read; an empty one
/// goes back to reading order. What is not a place, or a place twice, is refused.
#[test]
fn the_users_order_comes_first_and_only_places_may_be_in_it() {
    let (mut s, [church, tower, hall, square, house]) = places();
    run(&mut s, "finish.place_key", json!({"order": [hall, square]}));
    assert_eq!(numbered(&s), [hall, square, tower, church]);
    let r = fantasymapcraft_tools::registry().unwrap();
    let road = street(&mut s, "street", json!([[-300, 280], [300, 280]]));
    for bad in [json!([house]), json!([road]), json!([church, church]), json!([999_999])] {
        assert!(call(&r, &mut s, "finish.place_key", json!({"order": bad})).is_err(), "{bad} is refused");
    }
    assert_eq!(numbered(&s), [hall, square, tower, church], "a refusal changes nothing");
    run(&mut s, "finish.place_key", json!({"order": []}));
    assert_eq!(numbered(&s), [tower, church, square, hall]);
}

/// A label points to a place it is given, stops pointing when told 0, and cannot point to itself or
/// to a street.
#[test]
fn a_label_points_to_its_place_until_told_not_to() {
    let (mut s, [church, ..]) = places();
    let r = fantasymapcraft_tools::registry().unwrap();
    let style = fantasymapcraft_tools::label::styles(s.look().unwrap(), s.packs()).first().unwrap().clone();
    let add = json!({"text": "St Anne", "style": style, "anchor": {"point": [250, -250]}, "leader": church});
    let label = run(&mut s, "label.add", add)["ids"]["object"].as_u64().unwrap();
    let leader = |s: &Session| match s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(label).unwrap()).unwrap().payload() {
        Payload::Label(l) => l.leader.map(|id| id.raw()),
        _ => panic!("a label"),
    };
    assert_eq!(leader(&s), Some(church));
    let road = street(&mut s, "street", json!([[-300, 280], [300, 280]]));
    for bad in [label, road, 999_999] {
        assert!(call(&r, &mut s, "label.edit", json!({"id": label, "leader": bad})).is_err(), "pointing to {bad} is refused");
    }
    run(&mut s, "label.edit", json!({"id": label, "leader": 0}));
    assert_eq!(leader(&s), None);
}

/// A key is reached and moved like any object (its anchor is its corner), and is not duplicated: a
/// map has one.
#[test]
fn a_key_moves_like_any_object_and_is_not_duplicated() {
    let (mut s, _) = places();
    let key = run(&mut s, "finish.place_key", json!({"x": -200, "y": -200}))["ids"]["object"].as_u64().unwrap();
    let at = |s: &Session| fantasymapcraft_tools::finish::place_key(s.map().unwrap()).unwrap().1.at;
    let before = at(&s);
    run(&mut s, "object.move", json!({"ids": [key], "offset": [30, -10]}));
    let after = at(&s);
    assert!(after.x > before.x && after.y < before.y, "{before:?} to {after:?}");
    let map = s.map().unwrap();
    let object = map.object(fantasymapcraft_base::ObjectId::from_raw(key).unwrap()).unwrap();
    let anchor = fantasymapcraft_tools::interact::select::anchor(map, object, &mut fantasymapcraft_tools::interact::select::Extents::new());
    assert_eq!(anchor, Some(after), "reached at its corner");
    let r = fantasymapcraft_tools::registry().unwrap();
    assert!(call(&r, &mut s, "object.duplicate", json!({"ids": [key], "offset": [10, 10]})).is_err(), "one key a map");
}

/// An empty heading takes the key's away, as its description says.
#[test]
fn a_keys_heading_is_taken_away_by_an_empty_one() {
    let (mut s, _) = places();
    run(&mut s, "finish.place_key", json!({"title": "Places"}));
    let heading = |s: &Session| fantasymapcraft_tools::finish::place_key(s.map().unwrap()).unwrap().1.title.clone();
    assert!(heading(&s).is_some());
    run(&mut s, "finish.place_key", json!({"title": " "}));
    assert_eq!(heading(&s), None);
}

/// The frame moved farther in takes the key's panel along where its lines would cross it, in its one step, and the numbers stay on their
/// places; a locked key stays, and so does one put across the frame by hand.
#[test]
fn a_frame_takes_the_keys_panel_along_and_leaves_its_numbers() {
    let mut s = places().0.with_fonts(fantasymapcraft_tools::host_fonts());
    run(&mut s, "finish.frame", json!({"inset": 2.0}));
    run(&mut s, "finish.place_key", json!({}));
    let key = |s: &Session| fantasymapcraft_tools::finish::place_key(s.map().unwrap()).map(|(id, k)| (id.raw(), k.at)).unwrap();
    let panel = |s: &mut Session| {
        let id = key(s).0;
        let b = run(s, "object.describe", json!({"id": id}))["bounds"].clone();
        ["x0", "y0", "x1", "y1"].map(|side| b[side].as_f64().unwrap())
    };
    let half = s.map().unwrap().longer_side_mu() / 2.0;
    let inside = |[x0, y0, x1, y1]: [f64; 4], inset: f64| x0 >= inset - half && y0 >= inset - half && x1 <= half - inset && y1 <= half - inset;
    let deep = half * 0.3;
    let (was, before, order) = (panel(&mut s), hash(&s), numbered(&s));
    assert!(inside(was, 2.0) && !inside(was, deep), "{was:?}");
    let out = run(&mut s, "finish.frame", json!({"inset": deep}));
    assert_eq!(out["moved_in"], json!([key(&s).0]));
    let now = panel(&mut s);
    assert!(inside(now, deep), "{now:?}");
    let size = |[x0, y0, x1, y1]: [f64; 4]| [x1 - x0, y1 - y0];
    assert!(size(now).iter().zip(size(was)).all(|(a, b)| (a - b).abs() < 0.1), "the same panel");
    assert_eq!(numbered(&s), order);
    run(&mut s, "history.undo", json!({}));
    assert_eq!(hash(&s), before, "one step");

    let id = key(&s).0;
    run(&mut s, "object.set_locked", json!({"ids": [id], "locked": true}));
    run(&mut s, "finish.frame", json!({"inset": deep}));
    assert_eq!(panel(&mut s), was, "locked");
    run(&mut s, "object.set_locked", json!({"ids": [id], "locked": false}));
    let across = panel(&mut s);
    run(&mut s, "finish.frame", json!({"inset": deep + 5.0}));
    assert_eq!(panel(&mut s), across, "one that lies across the frame stays there");
}
