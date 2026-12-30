//! `battle.cave` (R7 B10): a cave dug in a Battle map's rock, joined with the caves it meets, filled in again, and its
//! rock as a virtual tabletop sees it.

use super::*;
use crate::rooms::{battle_map, rect};
use fantasymapcraft_doc::{CoreKind, Map, Payload, SurfaceKind};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};

/// The map's caves by id, in the order they are drawn.
fn caves(s: &Session) -> Vec<(u64, MultiPolygon)> {
    let map = s.map().unwrap();
    let ids = map.layer(CoreKind::BattleGround).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec());
    ids.filter_map(|id| match map.object(id)?.payload() {
        Payload::Surface(s) if s.kind == SurfaceKind::Cave => Some((id.raw(), s.area.clone())),
        _ => None,
    })
    .collect()
}

fn dig(s: &mut Session, p: Value) -> Outcome {
    call(&fantasymapcraft_tools::registry().unwrap(), s, "battle.cave", p.clone()).unwrap_or_else(|e| panic!("{p}: {e:?}"))
}

fn size(m: &MultiPolygon) -> f64 {
    m.polygons().iter().flat_map(|p| p.rings()).map(|r| fantasymapcraft_battle::grid::twice_area(r.points()) as f64 / 2.0).sum::<f64>().abs()
}

fn square(map: &Map, x0: i64, y0: i64, x1: i64, y1: i64) -> fantasymapcraft_geom::Ring {
    let at = |x: i64, y: i64| GridPoint::new(x * 1024, y * 1024);
    fantasymapcraft_geom::Ring::new([at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)], &map.meta().limits).unwrap()
}

fn outside(m: &MultiPolygon, of: &MultiPolygon, map: &Map) -> f64 {
    size(&boolean(m, of, BoolOp::Difference, &map.meta().limits, &BooleanBudget::default()).unwrap())
}

/// A cave's edge is rough about the outline it was given, the same for the same seed; rock never closes a tunnel however
/// rough. What is dug joins every cave it meets into the first, whose id and name stay, and takes nothing from any;
/// filled in, a cave gives rock back there alone, and one with nothing left goes. Each is one step to undo.
#[test]
fn caves_join_where_they_meet_and_fill_in_again_each_in_one_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let cell = s.map().unwrap().cell_side() as f64 / 1024.0;
    let boxed = |x0: f64, y0: f64, x1: f64, y1: f64| rect(x0 * cell, y0 * cell, x1 * cell, y1 * cell);
    let west = dig(&mut s, json!({"outline": boxed(-8.0, -2.0, -4.0, 2.0), "seed": 1, "name": "Den"})).value["ids"]["object"].as_u64().unwrap();
    let mut again = battle_map();
    dig(&mut again, json!({"outline": boxed(-8.0, -2.0, -4.0, 2.0), "seed": 1}));
    assert_eq!(caves(&s)[0].1, caves(&again)[0].1, "the same seed digs the same edge");
    let edge: Vec<GridPoint> = caves(&s)[0].1.rings().flat_map(|r| r.points().to_vec()).collect();
    let side = s.map().unwrap().cell_side();
    assert!(edge.len() > 40 && edge.iter().any(|p| p.x % (side / 16) != 0), "rough, off the grid: {} points", edge.len());

    dig(&mut s, json!({"outline": boxed(4.0, -2.0, 8.0, 2.0), "seed": 2}));
    let before = s.map().unwrap().clone();
    let two = caves(&s);
    assert_eq!(two.len(), 2);
    let out = dig(&mut s, json!({"tunnel": [[-6.0 * cell, 0.0], [6.0 * cell, 0.0]], "width": 1, "rough": 1, "seed": 3}));
    let one = caves(&s);
    assert_eq!((one.len(), one[0].0, one[0].1.polygons().len()), (1, west, 1), "one cave, all of it joined: {:?}", out.value);
    assert_eq!(out.value["joined"], json!([two[1].0]));
    assert_eq!(s.map().unwrap().objects().iter().find(|o| o.id().raw() == west).unwrap().name(), "Den");
    for (_, was) in &two {
        assert_eq!(outside(was, &one[0].1, &before), 0.0, "what was open stays open");
    }
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(caves(&s), two, "one undo takes it all back");

    dig(&mut s, json!({"outline": boxed(-7.0, -8.0, 9.0, 8.0), "rough": 0, "fill": true}));
    let left = caves(&s);
    assert_eq!((left.len(), left[0].0), (1, west), "the cave wholly filled in is gone");
    assert!(size(&left[0].1) < size(&two[0].1) && outside(&left[0].1, &two[0].1, &before) == 0.0);
    assert!(call(&r, &mut s, "battle.cave", json!({"outline": boxed(4.0, -2.0, 8.0, 2.0), "fill": true})).is_err(), "there is none there now");
}

/// A tunnel that turns back over itself is open all along, at any width it takes; one dug along a cave's edge joins it;
/// and one that meets a cave in a hidden layer leaves that alone, said, and shows.
#[test]
fn a_tunnel_stays_open_where_it_turns_back_and_joins_what_it_touches_and_shows() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let flat = |pts: Value| json!({"outline": pts, "rough": 0});
    dig(&mut s, json!({"tunnel": [[0, 0], [640, 0], [320, 0]], "width": 1, "rough": 0}));
    let (back, map) = (caves(&s)[0].1.clone(), s.map().unwrap().clone());
    let along = MultiPolygon::from_loops(&[square(&map, 0, -32, 640, 32)], &map.meta().limits, &BooleanBudget::default()).unwrap();
    assert_eq!(outside(&along, &back, &map), 0.0);
    dig(&mut s, json!({"tunnel": [[0, 0], [256, 0]], "width": 20, "rough": 0}));
    call(&r, &mut s, "history.undo", json!({})).unwrap();

    dig(&mut s, flat(rect(0.0, 32.0, 128.0, 160.0)));
    assert_eq!((caves(&s).len(), caves(&s)[0].1.polygons().len()), (1, 1), "they share an edge");

    let layer = s.map().unwrap().layer(CoreKind::BattleGround).unwrap().insert_into.0.raw();
    call(&r, &mut s, "layer.add", json!({"core": "battle.ground", "name": "More"})).unwrap();
    call(&r, &mut s, "layer.set_visible", json!({"layer": layer, "on": false})).unwrap();
    let more = s.map().unwrap().layer(CoreKind::BattleGround).unwrap().nodes.iter().map(|n| n.id.0.raw()).find(|&n| n != layer).unwrap();
    let was = caves(&s)[0].clone();
    let mut p = flat(rect(64.0, 0.0, 512.0, 256.0));
    p["layer"] = json!(more);
    let out = dig(&mut s, p);
    assert!(out.notices.iter().any(|m| m.english().contains("hidden")), "{:?}", out.notices);
    assert_eq!((caves(&s).len(), caves(&s).contains(&was)), (2, true));
    let rock = call(&r, &mut s, "export.vtt_preview", json!({})).unwrap().value["rock"].clone();
    assert_eq!(rock.as_array().unwrap().len(), 1, "what shows alone: {rock}");
}

/// A tunnel drawn just up to a cave's edge opens into it and one up to a room's wall goes under that wall, whatever the
/// seeds; one that ends far from both ends where it was drawn.
#[test]
fn a_tunnel_drawn_up_to_a_cave_or_a_room_leaves_no_rock_between() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    call(&r, &mut s, "battle.room", json!({"corners": rect(-768.0, -128.0, -512.0, 128.0)})).unwrap();
    for seed in 0..12 {
        dig(&mut s, json!({"outline": rect(0.0, -256.0, 512.0, 256.0), "rough": 1, "seed": seed}));
        let out = dig(&mut s, json!({"tunnel": [[0, 0], [-512, 0]], "rough": 1, "seed": seed + 100}));
        let dug = caves(&s);
        assert_eq!((out.value["new"].as_bool(), dug.len(), dug[0].1.polygons().len()), (Some(false), 1, 1), "seed {seed}");
        let map = s.map().unwrap().clone();
        let at_wall = MultiPolygon::from_loops(&[square(&map, -522, -16, -502, 16)], &map.meta().limits, &BooleanBudget::default()).unwrap();
        assert_eq!(outside(&at_wall, &dug[0].1, &map), 0.0, "seed {seed}: it is open all through the wall");
        for _ in 0..2 {
            call(&r, &mut s, "history.undo", json!({})).unwrap();
        }
    }
    dig(&mut s, json!({"tunnel": [[0, 512], [256, 512]], "rough": 0}));
    let b = caves(&s)[0].1.bounds().unwrap();
    assert_eq!((b.min().x, b.max().x), (0, 256 * 1024));
}

/// A locked cave is neither joined nor filled in, said; the rock drawn between it and one dug over a part of it stops
/// sight as drawn, and that drawn under the later one does not.
#[test]
fn a_locked_cave_is_left_as_it_is() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let id = dig(&mut s, json!({"outline": rect(0.0, 0.0, 256.0, 256.0)})).value["ids"]["object"].as_u64().unwrap();
    call(&r, &mut s, "object.set_locked", json!({"ids": [id], "locked": true})).unwrap();
    let was = caves(&s)[0].clone();
    let out = dig(&mut s, json!({"outline": rect(128.0, 0.0, 512.0, 256.0)}));
    assert!(out.notices.iter().any(|m| m.english().contains("locked")));
    assert_eq!((caves(&s).len(), &caves(&s)[0]), (2, &was));
    let rock: Vec<Vec<[f64; 2]>> = serde_json::from_value(call(&r, &mut s, "export.vtt_preview", json!({})).unwrap().value["rock"].clone()).unwrap();
    let near = |x: f64| rock.iter().flatten().filter(|p| (p[0] - x).abs() < 34.0 && p[1] > 64.0 && p[1] < 192.0).count();
    assert!(near(128.0) > 0 && near(256.0) == 0, "{rock:?}");
}

/// What a virtual tabletop is told of a cave with a room over a part of it: rock along the cave's edge, none inside the
/// room, ending on the room's walls, so no light goes between; a wall run into the rock has no end light goes round.
#[test]
fn a_caves_rock_blocks_sight_up_to_the_walls_of_a_room_over_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    dig(&mut s, json!({"outline": rect(0.0, -256.0, 768.0, 256.0), "seed": 4}));
    let see = |s: &mut Session| call(&r, s, "export.vtt_preview", json!({})).unwrap();
    let alone = see(&mut s).value["rock"].as_array().unwrap().clone();
    assert!(alone.len() == 1 && alone[0].as_array().unwrap().first() == alone[0].as_array().unwrap().last(), "one closed face");
    let edge = caves(&s)[0].1.rings().map(|r| r.points().len()).sum::<usize>();
    assert!(alone[0].as_array().unwrap().len() < edge, "without points no one would see");

    call(&r, &mut s, "battle.room", json!({"corners": rect(-256.0, -128.0, 256.0, 128.0)})).unwrap();
    call(&r, &mut s, "battle.wall", json!({"steps": [[512.0, 0.0], [512.0, 448.0]]})).unwrap();
    let seen = see(&mut s);
    let rock: Vec<Vec<[f64; 2]>> = serde_json::from_value(seen.value["rock"].clone()).unwrap();
    let within = |[x, y]: [f64; 2], by: f64| (-256.0 + by..=256.0 - by).contains(&x) && (-128.0 + by..=128.0 - by).contains(&y);
    let ends: Vec<[f64; 2]> = rock.iter().flat_map(|l| [l[0], l[l.len() - 1]]).collect();
    assert!(rock.iter().flatten().all(|&p| !within(p, 0.01)), "none in the room");
    assert!(!ends.is_empty() && ends.iter().all(|&e| within(e, -0.01)), "each face ends on its walls: {ends:?}");
    let loose = seen.value["loose_ends"].as_array().unwrap();
    assert_eq!((loose.len(), &loose[0]["at"]), (1, &json!([512.0, 0.0])), "its end in the rock is sealed, the one in the cave is not");
}
