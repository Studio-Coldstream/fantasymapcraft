//! A Battle map's rooms, walls and openings (R7 §3): `battle.room`, `battle.wall`, `battle.opening` and
//! `battle.delete` keep one wall plan in the Walls layer, each edit one undo step that gives back every id and
//! attachment; what the plan does that was not asked is said; other maps refuse them, saying why.

use super::*;
use fantasymapcraft_base::Explain;
use fantasymapcraft_doc::{CoreKind, Payload, WallPlan};

pub(crate) fn battle_map() -> Session {
    let mut s = Session::new();
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"battle"})).unwrap();
    s
}

/// The map's wall plan, if it has one.
pub(crate) fn plan(s: &Session) -> Option<WallPlan> {
    let map = s.map().unwrap();
    map.layer(CoreKind::BattleWalls)?.nodes.iter().find_map(|n| match &n.kind {
        fantasymapcraft_doc::NodeKind::Layer { objects } => objects.iter().find_map(|&o| match map.object(o)?.payload() {
            Payload::WallPlan(p) => Some(p.clone()),
            _ => None,
        }),
        _ => None,
    })
}

/// A rectangle's corners in map units.
pub(crate) fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

fn run(r: &Registry, s: &mut Session, tool: &str, p: Value) -> Outcome {
    call(r, s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.error.message().english()))
}

#[test]
fn each_edit_is_one_undo_step_that_gives_back_every_id_and_attachment() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let mut states = vec![plan(&s)];
    let west = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)})).value["room"].as_u64().unwrap();
    states.push(plan(&s));
    // A room against the first shares the wall there: the first room's wall is split, keeping its id on one part.
    let east = run(&r, &mut s, "battle.room", json!({"corners":rect(256.0, 64.0, 512.0, 192.0),"material":"timber","floor":"planks"})).value;
    assert!(!east["changes"]["split"].as_array().unwrap().is_empty(), "the shared wall is split: {east}");
    states.push(plan(&s));
    let shared = plan(&s).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":shared,"at":16.0,"kind":"double_door","state":"locked"})).value["opening"].as_u64().unwrap();
    states.push(plan(&s));
    // Sliding it along its wall moves it there and keeps it on that wall; sliding it to where it is is refused.
    let at = |s: &Session| plan(s).unwrap().openings.iter().find(|o| o.id == door).map(|o| (o.host, o.at)).unwrap();
    let before = at(&s);
    run(&r, &mut s, "battle.slide", json!({"opening":door,"at":48.0}));
    assert!(at(&s).0 == before.0 && at(&s).1 != before.1, "slid along its wall: {before:?} to {:?}", at(&s));
    assert!(call(&r, &mut s, "battle.slide", json!({"opening":door,"at":48.0})).is_err(), "a slide to where it is changes nothing");
    states.push(plan(&s));
    run(&r, &mut s, "battle.wall", json!({"steps":[[64, 64], [64, 192]],"blocks":false}));
    states.push(plan(&s));
    // Deleting the first room takes its own walls but leaves the shared one, with its door, to the second.
    let gone = run(&r, &mut s, "battle.delete", json!({"room":west})).value;
    assert!(!gone["changes"]["removed"].as_array().unwrap().is_empty());
    let after = plan(&s).unwrap();
    assert!(after.openings.iter().any(|o| o.id == door && o.host == shared), "the shared wall keeps its door");
    assert!(after.rooms.iter().all(|room| room.id != west));
    // Every undo gives back the plan before its edit, bit for bit; every redo the plan after it.
    for i in (0..states.len()).rev() {
        assert_eq!(plan(&s), if i + 1 < states.len() { states[i + 1].clone() } else { Some(after.clone()) });
        run(&r, &mut s, "history.undo", json!({}));
        assert_eq!(plan(&s), states[i], "undo {i}");
    }
    for state in states.iter().skip(1) {
        run(&r, &mut s, "history.redo", json!({}));
        assert_eq!(plan(&s), *state);
    }
}

#[test]
fn what_the_plan_does_unasked_is_said_and_what_it_cannot_do_is_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)}));
    let bounding = plan(&s).unwrap().walls[0].id;
    let refused = |s: &mut Session, tool: &str, p: Value| {
        let before = hash(s);
        let e = call(&r, s, tool, p.clone()).err().unwrap_or_else(|| panic!("{tool} {p} is refused"));
        assert_eq!(hash(s), before, "{tool} {p} changed nothing");
        e.error.message().english().to_owned()
    };
    // A wall of a room's outline is the room's: deleting it alone is refused, naming the room.
    assert!(refused(&mut s, "battle.delete", json!({"wall":bounding})).contains("room"));
    // A room over another's ground is refused.
    assert!(refused(&mut s, "battle.room", json!({"corners":rect(128.0, 128.0, 384.0, 384.0)})).contains("cannot overlap"));
    // An opening placed past its wall's end is moved back onto it, said.
    let placed = run(&r, &mut s, "battle.opening", json!({"wall":bounding,"at":100000.0}));
    assert!(placed.notices.iter().any(|m| m.english().contains("moved along its wall")), "{:?}", placed.notices);
    // A freestanding wall goes with its openings, said.
    let free = run(&r, &mut s, "battle.wall", json!({"steps":[[600, 0], [600, 256]]})).value["walls"][0].as_u64().unwrap();
    let window = run(&r, &mut s, "battle.opening", json!({"wall":free,"at":64.0,"kind":"window"}));
    // A state the drawing does not show is kept, and said when it is set (rule 15).
    let unshown = |out: &Outcome| out.notices.iter().any(|m| m.english().contains("does not show"));
    assert!(!unshown(&placed) && !unshown(&window), "{:?}", window.notices);
    let open = run(&r, &mut s, "battle.set_opening", json!({"opening":window.value["opening"],"state":"open"}));
    assert!(unshown(&open), "{:?}", open.notices);
    let deleted = run(&r, &mut s, "battle.delete", json!({"wall":free}));
    assert!(deleted.notices.iter().any(|m| m.english().contains("went with its wall")), "{:?}", deleted.notices);
}

/// `battle.describe` gives what an edit made, and says which room a point is in and where on which wall a door put there
/// would stand, as `battle.opening` takes them.
#[test]
fn a_battle_map_is_described_with_the_wall_and_the_place_on_it_nearest_a_point() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let cell = s.map().unwrap().cell_side() as f64 / 1024.0;
    let room = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 4.0 * cell, 3.0 * cell),"floor":"planks"})).value["room"].clone();
    let told = run(&r, &mut s, "battle.describe", json!({"at":[1.5 * cell, 0.25 * cell]})).value;
    let one = &told["rooms"][0];
    assert_eq!((&one["room"], &one["floor"], &one["cells"]), (&room, &json!("planks"), &json!(12.0)), "{told}");
    assert_eq!((told["rooms"].as_array().unwrap().len(), told["walls"].as_array().unwrap().len()), (1, 4));
    assert_eq!(told["here"]["room"], room);
    let wall = &told["here"]["nearest_wall"];
    assert_eq!(wall["away"].as_f64().unwrap(), 0.25 * cell);
    let door = run(&r, &mut s, "battle.opening", json!({"wall":wall["wall"],"at":wall["along"]})).value["opening"].clone();
    let after = run(&r, &mut s, "battle.describe", json!({"at":[-cell, -cell]})).value;
    assert_eq!((&after["openings"][0]["opening"], &after["openings"][0]["wall"]), (&door, &wall["wall"]), "{after}");
    assert_eq!(after["here"]["room"], Value::Null, "outside");
}

/// Joining, cutting and splitting rooms and moving a corner through their commands (R7 B8, HP-10 rules 3.6, 3.7, 9):
/// each is one undo step that gives the plan back bit for bit, its result names the rooms and walls that went or were
/// made, and a door on a wall a join takes away goes, said, and comes back on undo.
#[test]
fn joining_cutting_and_splitting_rooms_each_say_what_changed_and_undo_bit_for_bit() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let west = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)})).value["room"].as_u64().unwrap();
    let east = run(&r, &mut s, "battle.room", json!({"corners":rect(256.0, 0.0, 512.0, 256.0),"floor":"planks"})).value["room"].as_u64().unwrap();
    let shared = plan(&s).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":shared,"at":64.0})).value["opening"].as_u64().unwrap();
    let mut states = vec![plan(&s)];
    // Join: the shared wall goes with its door, said; the room with the higher id goes.
    let joined = run(&r, &mut s, "battle.merge", json!({"room":east,"with":west}));
    let ch = &joined.value["changes"];
    assert_eq!(joined.value["room"], west.min(east), "{}", joined.value);
    assert!(ch["removed"].as_array().unwrap().contains(&json!(shared)), "the shared wall is taken away: {ch}");
    assert!(ch["rooms_gone"].as_array().unwrap().contains(&json!(west.max(east))), "{ch}");
    assert!(ch["openings_gone"].as_array().unwrap().contains(&json!(door)), "{ch}");
    assert!(joined.notices.iter().any(|m| m.english().contains("went with its wall")), "{:?}", joined.notices);
    let after = plan(&s).unwrap();
    assert!(after.rooms.len() == 1 && after.openings.is_empty() && after.walls.iter().all(|w| w.left.is_none() || w.right.is_none()));
    states.push(plan(&s));
    // Cut a corner: new walls along the cut, the room keeps its id, its ground is smaller.
    let room = west.min(east);
    let walls = |s: &Session| plan(s).unwrap().walls.iter().map(|w| json!(w.id)).collect::<Vec<_>>();
    let was = walls(&s);
    let cut = run(&r, &mut s, "battle.cut", json!({"room":room,"outline":rect(384.0, 128.0, 640.0, 384.0)}));
    assert_eq!(cut.value["room"], room);
    // What it names as added is there now, and what it names as removed was there before.
    let (added, removed) = (cut.value["changes"]["added"].as_array().unwrap(), cut.value["changes"]["removed"].as_array().unwrap());
    assert!(!added.is_empty() && added.iter().all(|w| walls(&s).contains(w)), "{}", cut.value);
    assert!(removed.iter().all(|w| was.contains(w)), "{}", cut.value);
    assert!(plan(&s).unwrap().rooms.iter().any(|x| x.id == room));
    states.push(plan(&s));
    // Split across: the larger part keeps the id, the other is a new room.
    let split = run(&r, &mut s, "battle.split", json!({"room":room,"line":[[128.0, -64.0], [128.0, 320.0]]}));
    let new = split.value["changes"]["rooms_new"].as_array().unwrap().clone();
    assert_eq!(new.len(), 1, "{}", split.value);
    assert_eq!(plan(&s).unwrap().rooms.len(), 2);
    states.push(plan(&s));
    // Move the outer corner: the walls that end there keep their ids.
    let ids = |s: &Session| plan(s).unwrap().walls.iter().map(|w| w.id).collect::<Vec<_>>();
    let before = ids(&s);
    let moved = run(&r, &mut s, "battle.move_corner", json!({"from":[0.0, 0.0],"to":[-64.0, -32.0]}));
    assert_eq!(moved.value["moved"].as_array().unwrap().len(), 2, "two walls end at the corner: {}", moved.value);
    assert_eq!(ids(&s), before, "every wall keeps its id");
    states.push(plan(&s));
    for i in (1..states.len()).rev() {
        run(&r, &mut s, "history.undo", json!({}));
        assert_eq!(plan(&s), states[i - 1], "undo {i} gives back the plan before, bit for bit");
    }
    assert!(plan(&s).unwrap().openings.iter().any(|o| o.id == door && o.host == shared), "the door is back on its wall");
    for state in states.iter().skip(1) {
        run(&r, &mut s, "history.redo", json!({}));
        assert_eq!(plan(&s), *state);
    }
}

/// A join keeps the floor of the room with more ground, whichever is named first, the first named on a tie, or the
/// floor asked for; the result says which and from which room.
#[test]
fn a_join_keeps_the_larger_rooms_floor_or_the_one_asked_for() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let floor_of = |s: &Session, id: u64| plan(s).unwrap().rooms.iter().find(|x| x.id == id).map(|x| x.floor);
    // A small plank room drawn first (the lower id, which the joined room keeps) beside a larger flagstone hall.
    let mut s = battle_map();
    let small = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0),"floor":"planks"})).value["room"].as_u64().unwrap();
    let hall = run(&r, &mut s, "battle.room", json!({"corners":rect(256.0, 0.0, 1024.0, 256.0)})).value["room"].as_u64().unwrap();
    let was = (floor_of(&s, small), floor_of(&s, hall));
    assert_ne!(was.0, was.1);
    for (room, with) in [(small, hall), (hall, small)] {
        let joined = run(&r, &mut s, "battle.merge", json!({"room":room,"with":with}));
        assert_eq!(joined.value["floor_from"], hall, "{}", joined.value);
        assert_eq!(joined.value["floor"], "flagstone");
        assert_eq!(floor_of(&s, small.min(hall)), was.1, "the larger hall's floor");
        run(&r, &mut s, "history.undo", json!({}));
    }
    // Asked for, the floor is the one given, and no room is named as its source.
    let joined = run(&r, &mut s, "battle.merge", json!({"room":hall,"with":small,"floor":"grass"}));
    assert_eq!((joined.value["floor"].clone(), joined.value["floor_from"].clone()), (json!("grass"), Value::Null));
    assert!(floor_of(&s, small.min(hall)) != was.0 && floor_of(&s, small.min(hall)) != was.1);
    // Two rooms of the same ground: the first named gives its floor.
    let mut s = battle_map();
    let a = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0),"floor":"dirt"})).value["room"].as_u64().unwrap();
    let b = run(&r, &mut s, "battle.room", json!({"corners":rect(256.0, 0.0, 512.0, 256.0),"floor":"planks"})).value["room"].as_u64().unwrap();
    let floor_b = floor_of(&s, b);
    let joined = run(&r, &mut s, "battle.merge", json!({"room":b,"with":a}));
    assert_eq!(joined.value["floor_from"], b, "{}", joined.value);
    assert_eq!(floor_of(&s, a.min(b)), floor_b);
}

/// Changing a door's kind or state is one undo step that keeps its id, wall, place and width; asking for what it
/// already is, or for an opening that is not there, is refused and changes nothing.
#[test]
fn a_door_made_a_window_or_opened_keeps_its_place_and_undoes_in_one_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)}));
    let wall = plan(&s).unwrap().walls[0].id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":wall,"at":32.0})).value["opening"].as_u64().unwrap();
    let before = plan(&s).unwrap();
    let was = before.openings[0];
    let changed = run(&r, &mut s, "battle.set_opening", json!({"opening":door,"kind":"window","state":"open"}));
    assert_eq!(changed.value["opening"], door);
    let now = plan(&s).unwrap().openings[0];
    assert_eq!((now.id, now.host, now.at, now.width), (was.id, was.host, was.at, was.width), "only its kind and state change");
    assert!(now.kind != was.kind && now.state != was.state, "{now:?}");
    assert_eq!(plan(&s).unwrap().walls, before.walls);
    // Each part alone, and what it already is, refused.
    let state_only = run(&r, &mut s, "battle.set_opening", json!({"opening":door,"state":"locked"}));
    assert!(state_only.value["opening"] == door && plan(&s).unwrap().openings[0].kind == now.kind);
    let held = plan(&s);
    for p in [json!({"opening":door,"state":"locked"}), json!({"opening":door + 1,"state":"open"}), json!({"opening":door})] {
        assert!(call(&r, &mut s, "battle.set_opening", p.clone()).is_err(), "{p}");
    }
    assert_eq!(plan(&s), held, "nothing changed");
    run(&r, &mut s, "history.undo", json!({}));
    run(&r, &mut s, "history.undo", json!({}));
    assert_eq!(plan(&s).unwrap(), before, "two edits, two undo steps, bit for bit");
}

/// A point on a door's drawing names the door as well as its plan, through `object.at` (the canvas's pick): the
/// opening there and whether its layer is locked; the floor in the middle of the room names the plan alone.
#[test]
fn a_point_on_a_doors_drawing_names_the_door_of_the_plan() {
    use fantasymapcraft_tools::rooms::seen;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)}));
    let wall = plan(&s).unwrap().walls[0].id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":wall,"at":32.0})).value["opening"].as_u64().unwrap();
    let (o, w) = seen(s.map().unwrap()).unwrap().opening(door).unwrap();
    let t = (o.at + o.width / 2.0) / w.length();
    let middle = [w.a[0] + (w.b[0] - w.a[0]) * t, w.a[1] + (w.b[1] - w.a[1]) * t];
    let at = |s: &mut Session, p: [f64; 2]| run(&r, s, "object.at", json!({"x":p[0],"y":p[1]})).value["objects"].as_array().unwrap().clone();
    let hit = at(&mut s, middle);
    let openings: Vec<&Value> = hit.iter().filter_map(|o| o.get("opening")).collect();
    assert_eq!(openings, [&json!({"id":door,"locked":false})], "{hit:?}");
    let floor = at(&mut s, [128.0, 128.0]);
    assert!(!floor.is_empty() && floor.iter().all(|o| o.get("opening").is_none()), "the plan alone: {floor:?}");
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.openings","on":true}));
    assert!(at(&mut s, middle).iter().any(|o| o["opening"]["locked"] == true));
}

/// Every id a result names is true of the plan before and after the edit (review of #889), whatever the edit made
/// and undid within itself: a wall drawn in collinear steps is one wall, named once, and no join of its own steps is
/// named; across draws, crossings, cuts, splits, joins and corner moves, `added` and split-off children are walls the
/// plan has and had not, split parents and `moved` walls it had and has, `joined` and `absorbed` a wall it had into
/// one it has, `removed` walls it had and has not, and rooms and openings new or gone likewise.
#[test]
fn every_id_a_result_names_is_a_wall_room_or_opening_of_the_plan_before_or_after() {
    use std::collections::BTreeSet;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    type Sets = (BTreeSet<u64>, BTreeSet<u64>, BTreeSet<u64>);
    let sets = |s: &Session| -> Sets {
        let p = plan(s).unwrap_or_else(|| WallPlan::empty(6));
        (p.walls.iter().map(|w| w.id).collect(), p.rooms.iter().map(|r| r.id).collect(), p.openings.iter().map(|o| o.id).collect())
    };
    let list = |v: &Value| v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect::<Vec<_>>();
    let pairs = |v: &Value| v.as_array().unwrap().iter().map(|p| (p[0].as_u64().unwrap(), p[1].as_u64().unwrap())).collect::<Vec<_>>();
    let step = |s: &mut Session, tool: &str, p: Value| -> Value {
        let (wb, rb, ob) = sets(s);
        let out = run(&r, s, tool, p.clone()).value;
        let (wa, ra, oa) = sets(s);
        let ch = &out["changes"];
        let why = format!("{tool} {p}: {out}");
        assert!(list(&ch["added"]).iter().all(|w| wa.contains(w) && !wb.contains(w)), "added: {why}");
        assert!(pairs(&ch["split"]).iter().all(|(p, c)| wb.contains(p) && wa.contains(p) && wa.contains(c) && !wb.contains(c)), "split: {why}");
        assert!(pairs(&ch["joined"]).iter().all(|(k, g)| wa.contains(k) && wb.contains(g) && !wa.contains(g)), "joined: {why}");
        assert!(pairs(&ch["absorbed"]).iter().all(|(w, from)| wa.contains(w) && wb.contains(from)), "absorbed: {why}");
        assert!(list(&ch["removed"]).iter().all(|w| wb.contains(w) && !wa.contains(w)), "removed: {why}");
        assert!(list(&ch["moved"]).iter().all(|w| wb.contains(w) && wa.contains(w)), "moved: {why}");
        assert!(list(&ch["rooms_new"]).iter().all(|x| ra.contains(x) && !rb.contains(x)), "rooms_new: {why}");
        assert!(list(&ch["rooms_gone"]).iter().all(|x| rb.contains(x) && !ra.contains(x)), "rooms_gone: {why}");
        assert!(list(&ch["openings_gone"]).iter().all(|x| ob.contains(x) && !oa.contains(x)), "openings_gone: {why}");
        if let Some(walls) = out.get("walls") {
            assert!(list(walls).iter().all(|w| wa.contains(w)), "walls: {why}");
        }
        if let Some(moved) = out.get("moved") {
            assert!(list(moved).iter().all(|w| wb.contains(w) && wa.contains(w)), "moved: {why}");
        }
        out
    };
    // Two collinear steps make one wall: named once, and its own steps' join named nowhere.
    let line = step(&mut s, "battle.wall", json!({"steps":[[0, 0], [64, 0], [128, 0]]}));
    assert_eq!(list(&line["walls"]).len(), 1, "{line}");
    assert!(pairs(&line["changes"]["joined"]).is_empty() && list(&line["changes"]["added"]) == list(&line["walls"]), "{line}");
    let west = step(&mut s, "battle.room", json!({"corners":rect(0.0, 256.0, 256.0, 512.0)}))["room"].as_u64().unwrap();
    let east = step(&mut s, "battle.room", json!({"corners":rect(256.0, 256.0, 512.0, 512.0)}))["room"].as_u64().unwrap();
    let shared = plan(&s).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    step(&mut s, "battle.opening", json!({"wall":shared,"at":64.0}));
    // A wall across both rooms in collinear steps, a cut, a split, a corner move, a join.
    step(&mut s, "battle.wall", json!({"steps":[[-64, 384], [128, 384], [320, 384], [640, 384]]}));
    step(&mut s, "battle.cut", json!({"room":east,"outline":rect(448.0, 192.0, 576.0, 320.0)}));
    step(&mut s, "battle.split", json!({"room":west,"line":[[128.0, 192.0], [128.0, 576.0]]}));
    step(&mut s, "battle.move_corner", json!({"from":[0.0, 512.0],"to":[-32.0, 544.0]}));
    let rooms: Vec<u64> = plan(&s).unwrap().rooms.iter().map(|r| r.id).collect();
    let walls = plan(&s).unwrap().walls;
    let pair = rooms
        .iter()
        .flat_map(|a| rooms.iter().map(move |b| (*a, *b)))
        .find(|(a, b)| a != b && walls.iter().any(|w| (w.left, w.right) == (Some(*a), Some(*b)) || (w.left, w.right) == (Some(*b), Some(*a))));
    let (a, b) = pair.expect("two rooms that share a wall");
    step(&mut s, "battle.merge", json!({"room":a,"with":b}));
}

/// Who gives a room's corners in cells, not map units, gets a speck, and is told so; a room of one cell is a room.
#[test]
fn a_room_smaller_than_a_cell_says_what_its_corners_are_in() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let cell = s.map().unwrap().cell_side() as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    let told = |s: &mut Session, x1: f64, y1: f64| {
        let out = run(&r, s, "battle.room", json!({ "corners": rect(0.0, 0.0, x1, y1) }));
        out.notices.iter().any(|n| n.english().contains(&format!("a cell is {cell} of them")))
    };
    assert!(told(&mut s, 5.0, 4.0));
    let mut s = battle_map();
    assert!(!told(&mut s, cell, cell / 2.0));
}

/// A Cut outline reaches into a room their insides share any part of, also where its edges lie along the room's walls
/// (review of #889): the room's own four corners, and a larger shape sharing its top and bottom, each reach it and cut
/// it away; a shape beside it sharing only a wall, or one corner, reaches none; a Split line along a wall reaches none.
#[test]
fn a_cut_outline_along_a_rooms_walls_reaches_it() {
    use fantasymapcraft_tools::rooms::seen;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let room = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)})).value["room"].as_u64().unwrap();
    let pts = |v: Value| v.as_array().unwrap().iter().map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()]).collect::<Vec<_>>();
    let own = pts(rect(0.0, 0.0, 256.0, 256.0));
    let wider = pts(rect(-64.0, 0.0, 320.0, 256.0));
    let view = seen(s.map().unwrap()).unwrap();
    assert_eq!(view.rooms_reached(&own, true), vec![room], "its own corners");
    assert_eq!(view.rooms_reached(&wider, true), vec![room], "a wider shape sharing its top and bottom");
    assert!(view.rooms_reached(&pts(rect(256.0, 0.0, 512.0, 256.0)), true).is_empty(), "beside it, sharing a wall");
    assert!(view.rooms_reached(&pts(rect(256.0, 256.0, 512.0, 512.0)), true).is_empty(), "sharing a corner");
    assert!(view.rooms_reached(&[[0.0, 256.0], [256.0, 256.0]], false).is_empty(), "a split line along its wall");
    for outline in [rect(0.0, 0.0, 256.0, 256.0), rect(-64.0, 0.0, 320.0, 256.0)] {
        run(&r, &mut s, "battle.cut", json!({"room":room,"outline":outline}));
        assert!(plan(&s).is_none_or(|p| p.rooms.is_empty()), "the cut takes the room away");
        run(&r, &mut s, "history.undo", json!({}));
    }
}

/// What joining and cutting cannot do is refused, saying why, and changes nothing (rule 15): rooms that share no wall,
/// a cut that misses or would leave a sliver thinner than the grid, a line that divides nothing, a point that is no
/// corner, a corner moved so a room folds over another; and a cut over a whole room takes the room.
#[test]
fn joins_and_cuts_that_cannot_be_made_are_refused_saying_why() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let refused = |s: &mut Session, tool: &str, p: Value| {
        let before = plan(s);
        let e = call(&r, s, tool, p.clone()).err().unwrap_or_else(|| panic!("{tool} {p} is refused"));
        assert_eq!(plan(s), before, "{tool} {p} changed nothing");
        e.error.message().english().to_owned()
    };
    assert!(refused(&mut s, "battle.merge", json!({"room":1,"with":2})).contains("no rooms yet"));
    let a = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)})).value["room"].as_u64().unwrap();
    let b = run(&r, &mut s, "battle.room", json!({"corners":rect(512.0, 0.0, 768.0, 256.0)})).value["room"].as_u64().unwrap();
    assert!(refused(&mut s, "battle.merge", json!({"room":a,"with":b})).contains("share a wall"));
    assert!(refused(&mut s, "battle.merge", json!({"room":a,"with":99})).contains("no room"));
    assert!(refused(&mut s, "battle.cut", json!({"room":a,"outline":rect(300.0, 0.0, 400.0, 100.0)})).contains("change nothing"));
    // A cut leaving a sliver whose walls round onto each other on the grid (sub-cells of 4 map units at the default
    // cell; `battle/it::snapping::a_cut_that_leaves_its_room_a_sliver_is_refused_and_a_whole_cut_removes_it`).
    let sub = |pts: &[[i32; 2]]| pts.iter().map(|q| json!([1024 + 4 * q[0], 4 * q[1]])).collect::<Vec<_>>();
    let thin = run(&r, &mut s, "battle.room", json!({"corners":sub(&[[0, 0], [11, 0], [11, 1], [0, 1]])})).value["room"].as_u64().unwrap();
    let shape = sub(&[[-1, -1], [12, -1], [12, 2], [11, 2], [11, 1], [0, 0], [10, 1], [10, 2], [-1, 2]]);
    let sliver = refused(&mut s, "battle.cut", json!({"room":thin,"outline":shape}));
    assert!(sliver.contains("no ground"), "{sliver}");
    assert!(refused(&mut s, "battle.split", json!({"room":a,"line":[[300.0, 0.0], [300.0, 256.0]]})).contains("change nothing"));
    assert!(refused(&mut s, "battle.move_corner", json!({"from":[100.0, 100.0],"to":[120.0, 100.0]})).contains("no corner"));
    assert!(refused(&mut s, "battle.move_corner", json!({"from":[256.0, 0.0],"to":[600.0, 128.0]})).contains("fold"));
    // A cut over the whole room takes it.
    let whole = run(&r, &mut s, "battle.cut", json!({"room":b,"outline":rect(448.0, -64.0, 832.0, 320.0)}));
    assert!(whole.value["changes"]["rooms_gone"].as_array().unwrap().contains(&json!(b)), "{}", whole.value);
    assert!(whole.value["room"].is_null());
}

#[test]
fn other_maps_refuse_the_battle_commands_saying_why() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let before = hash(&s);
    let e = call(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 64.0, 64.0)})).unwrap_err();
    assert!(e.error.message().english().contains("World"), "{}", e.error.message().english());
    assert_eq!(hash(&s), before);
}

/// The paints of the filled paths each top group of `core` draws, and how many symbols it places, in the session's look.
fn drawn(s: &Session, core: CoreKind) -> (Vec<fantasymapcraft_derive::Paint>, usize) {
    drawn_in(s, core, s.map().unwrap().meta().extent)
}

/// [`drawn`], of the list for the region `region` alone (a tile).
fn drawn_in(s: &Session, core: CoreKind, region: fantasymapcraft_geom::GridRect) -> (Vec<fantasymapcraft_derive::Paint>, usize) {
    use fantasymapcraft_derive::*;
    fn walk(items: &[Item], paints: &mut Vec<Paint>, symbols: &mut usize) {
        for item in items {
            match item {
                Item::Path { paint, .. } => paints.push(*paint),
                Item::Instance { .. } => *symbols += 1,
                Item::Group { items, .. } => walk(items, paints, symbols),
                Item::Glyphs { .. } => {}
            }
        }
    }
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let built =
        build_display_list(view, s.look().unwrap(), Lod::FULL, region, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let (mut paints, mut symbols) = (Vec::new(), 0);
    for item in built.list.items() {
        if let Item::Group { layer, items, .. } = item
            && *layer == core
        {
            walk(items, &mut paints, &mut symbols);
        }
    }
    (paints, symbols)
}

/// A hall of flagstone and a corridor of planks with an open door between them, in a session of `look` and the host's
/// packs.
fn hall_and_corridor(look: fantasymapcraft_pack::Look) -> Session {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"battle"}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0),"floor":"flagstone"}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(256.0, 64.0, 512.0, 192.0),"floor":"planks","material":"timber"}));
    let shared = plan(&s).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    run(&r, &mut s, "battle.opening", json!({"wall":shared,"at":32.0,"state":"open"}));
    s
}

/// The filled paths of the core layer `core`, each its paint and its rings' points in map units.
fn paths_of(s: &Session, core: CoreKind) -> Vec<(fantasymapcraft_derive::Paint, Vec<Vec<[f64; 2]>>)> {
    paths_over(s, s.map().unwrap().meta().extent, core)
}

/// [`paths_of`] in the list for `region`.
fn paths_over(s: &Session, region: fantasymapcraft_geom::GridRect, core: CoreKind) -> Vec<(fantasymapcraft_derive::Paint, Vec<Vec<[f64; 2]>>)> {
    use fantasymapcraft_derive::*;
    fn walk(items: &[Item], out: &mut Vec<(Paint, Vec<Vec<[f64; 2]>>)>) {
        for item in items {
            match item {
                Item::Path { geom, paint, .. } => {
                    out.push((*paint, geom.rings().map(|r| r.points().iter().map(|p| [p.x as f64 / 1024.0, p.y as f64 / 1024.0]).collect()).collect()))
                }
                Item::Group { items, .. } => walk(items, out),
                _ => {}
            }
        }
    }
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let built =
        build_display_list(view, s.look().unwrap(), Lod::FULL, region, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let mut out = Vec::new();
    for item in built.list.items() {
        if let Item::Group { layer, items, .. } = item
            && *layer == core
        {
            walk(items, &mut out);
        }
    }
    out
}

/// Whether `p` is inside `rings` (even-odd).
fn covered(rings: &[Vec<[f64; 2]>], p: [f64; 2]) -> bool {
    rings
        .iter()
        .map(|r| {
            (0..r.len())
                .filter(|&i| {
                    let (a, b) = (r[i], r[(i + 1) % r.len()]);
                    (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
                })
                .count()
        })
        .sum::<usize>()
        % 2
        == 1
}

/// In Stone and Timber (what a new Battle map is drawn in) floors take the palette's colour of their kind, so
/// flagstone and planks differ, and a door is drawn by code in the Openings layer (a look with no palette, one fill
/// and a gap: `derive`'s own test). The leaf is there by its shape (review of #887, which found a count of colours
/// proved nothing): the open door's leaf reaches half its width and more off its wall, within its span; a shut
/// door's leaf lies across the middle of its gap over the threshold, in a paint of its own.
#[test]
fn stone_and_timber_floors_each_kind_in_its_colour_and_draws_the_door() {
    use fantasymapcraft_tools::rooms::seen;
    let mut st = hall_and_corridor(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap());
    let (floors, _) = drawn(&st, CoreKind::BattleFloors);
    assert!(floors.len() >= 2 && floors.iter().any(|p| *p != floors[0]), "two floor kinds, two colours: {floors:?}");
    // A shut door in the hall's west wall too.
    let r = fantasymapcraft_tools::registry().unwrap();
    let west = plan(&st).unwrap().walls.iter().find(|w| w.a.x == 0 && w.b.x == 0).unwrap().id;
    run(&r, &mut st, "battle.opening", json!({"wall":west,"at":96.0}));
    let view = seen(st.map().unwrap()).unwrap();
    let paths = paths_of(&st, CoreKind::BattleOpenings);
    for o in &view.openings {
        let w = view.walls.iter().find(|w| w.id == o.wall).unwrap();
        let len = w.length();
        let (ux, uy) = ((w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len);
        let mid = (o.at + o.width / 2.0) / len;
        let m = [w.a[0] + (w.b[0] - w.a[0]) * mid, w.a[1] + (w.b[1] - w.a[1]) * mid];
        let open = plan(&st).unwrap().openings.iter().any(|p| p.id == o.id && p.state != fantasymapcraft_doc::OpeningState::Closed);
        if open {
            let off = paths.iter().flat_map(|(_, rings)| rings.iter().flatten()).any(|p| {
                let (along, across) = ((p[0] - m[0]) * ux + (p[1] - m[1]) * uy, ((p[0] - m[0]) * -uy + (p[1] - m[1]) * ux).abs());
                along.abs() <= o.width / 2.0 && across >= o.width / 2.0 && across <= 1.2 * o.width
            });
            assert!(off, "the open door's leaf reaches off its wall");
        } else {
            let over: Vec<_> = paths.iter().filter(|(_, rings)| covered(rings, m)).map(|(p, _)| *p).collect();
            assert!(over.len() >= 2 && over.iter().any(|p| *p != over[0]), "the shut door's leaf over its threshold: {over:?}");
        }
    }
}

/// A Battle map in Stone and Timber holding one flagstone room, 512 map units a side, of `material`.
fn one_room(r: &Registry, material: &str) -> Session {
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(r, &mut s, "map.new", json!({"kind":"battle"}));
    run(r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 512.0, 512.0),"floor":"flagstone","material":material}));
    s
}

/// The shadow along a room's walls fades out with no step to see (D266), one tone over each point (faint layers one
/// over the other would tint the floor), and a doorway one can see through casts none, a shut one the wall's.
#[test]
fn a_rooms_shadow_fades_without_a_step_and_stops_at_an_open_doorway() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    let north = plan(&s).unwrap().walls.iter().find(|w| w.a.y == 0 && w.b.y == 0).unwrap().id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":north,"at":192.0,"width":128.0,"kind":"double_door"})).value["opening"].clone();
    // The shadow's strength at each of `points`: the see-through paints of the Walls layer over it.
    let shade = |s: &Session, points: &[[f64; 2]]| -> Vec<f64> {
        let paths = paths_of(s, CoreKind::BattleWalls);
        let over = |p: [f64; 2]| {
            let seen: Vec<f64> = paths
                .iter()
                .filter(|(_, rings)| covered(rings, p))
                .filter_map(|(paint, _)| match paint {
                    fantasymapcraft_derive::Paint::Solid(c) if c.0[3] < 255 => Some(f64::from(c.0[3])),
                    _ => None,
                })
                .collect();
            assert!(seen.len() <= 1, "one tone over {p:?}: {seen:?}");
            seen.first().copied().unwrap_or(0.0)
        };
        points.iter().map(|&p| over(p)).collect()
    };
    // Into the room from the wall's face, a half of its thickness in, to two thirds of a cell.
    let cell = s.map().unwrap().cell_side() as f64 / 1024.0;
    let face = cell * 2.5 / 16.0 + 0.3;
    let inward = |x: f64| (0..80).map(|k| [x, face + cell * f64::from(k) / 120.0]).collect::<Vec<_>>();
    let fade = shade(&s, &inward(100.3));
    assert!(fade[0] > 0.0 && fade.last() == Some(&0.0), "dark at the wall and gone in the room: {fade:?}");
    for w in fade.windows(2) {
        assert!(w[1] <= w[0] && w[0] - w[1] < fade[0] / 4.0, "lighter by a little at a time: {fade:?}");
    }
    let middle = inward(256.3);
    assert_eq!(shade(&s, &middle), fade, "a shut door casts the wall's shadow");
    run(&r, &mut s, "battle.set_opening", json!({"opening":door,"state":"open"}));
    // From jamb to jamb, and right beside each the wall still casts its own.
    for x in [192.6, 200.3, 256.3, 312.3, 319.4] {
        assert!(shade(&s, &inward(x)).iter().all(|a| *a == 0.0), "an open one lets the light through, at {x}");
    }
    for x in [191.3, 320.7] {
        assert_eq!(shade(&s, &inward(x)), fade, "the wall beside it, at {x}");
    }
}

/// An open double door has two leaves, one swung from each jamb, neither longer than the half of the gap it shuts; a
/// raised portcullis shows its bars between its jambs, so it does not read as an arch or an empty gap.
#[test]
fn an_open_double_door_swings_two_leaves_and_a_raised_portcullis_shows_its_bars() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    let north = plan(&s).unwrap().walls.iter().find(|w| w.a.y == 0 && w.b.y == 0).unwrap().id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":north,"at":192.0,"width":128.0,"kind":"double_door","state":"open"})).value["opening"].clone();
    // What lies past the wall's face, into the room, left and right of the gap's middle.
    let off: Vec<[f64; 2]> =
        paths_of(&s, CoreKind::BattleOpenings).iter().flat_map(|(_, rings)| rings.iter().flatten().copied()).filter(|p| p[1] > 16.0).collect();
    for side in [-1.0, 1.0] {
        let leaf: Vec<&[f64; 2]> = off.iter().filter(|p| (p[0] - 256.0) * side > 0.0).collect();
        assert!(!leaf.is_empty() && leaf.iter().all(|p| (p[0] - 256.0).abs() > 32.0), "a leaf at each jamb, none in the way between");
    }
    let deepest = off.iter().map(|p| p[1]).fold(0.0, f64::max);
    assert!(deepest < 128.0 * 0.75, "each leaf shuts half the gap: {deepest}");
    run(&r, &mut s, "battle.set_opening", json!({"opening":door,"kind":"portcullis","state":"open"}));
    let bars = paths_of(&s, CoreKind::BattleOpenings)
        .iter()
        .filter(|(paint, _)| matches!(paint, fantasymapcraft_derive::Paint::Solid(c) if c.0[3] < 255))
        .flat_map(|(_, rings)| rings.iter())
        .filter(|r| r.iter().all(|p| (p[0] - 256.0).abs() < 64.0))
        .count();
    assert!(bars >= 2, "the raised bars between the jambs: {bars}");
}

/// Where a timber wall ends against a stone one, the stone runs whole through the corner (D266): over the stone wall's
/// face there, the paint on top is the one it has along the rest of the wall.
#[test]
fn a_stone_wall_runs_whole_past_a_timber_wall_that_meets_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    run(&r, &mut s, "battle.room", json!({"corners":rect(512.0, 128.0, 1024.0, 384.0),"floor":"planks","material":"timber"}));
    let paths = paths_of(&s, CoreKind::BattleWalls);
    let top = |p: [f64; 2]| paths.iter().rfind(|(_, rings)| covered(rings, p)).map(|(paint, _)| *paint);
    // Just inside the east face of the stone wall, by the timber wall's line and away from it.
    let x = 512.0 + 64.0 * 2.5 / 16.0 - 1.0;
    let (there, away) = (top([x, 128.3]), top([x, 60.3]));
    assert!(away.is_some() && there == away, "at the corner {there:?}, along the wall {away:?}");
    assert_ne!(top([600.3, 128.3]), away, "the timber wall is not painted as the stone one");
}

/// Where a timber wall meets a stone one at a slant nothing of their join is left bare: every point of the band the
/// walls make together is painted (review of #900).
#[test]
fn stone_and_timber_meeting_at_a_slant_leave_no_hole() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    run(&r, &mut s, "battle.wall", json!({"steps":[[640.0, 64.0], [960.0, 64.0]],"material":"stone"}));
    run(&r, &mut s, "battle.wall", json!({"steps":[[640.0, 64.0], [960.0, 256.0]],"material":"timber"}));
    let drawn = fantasymapcraft_battle::stored::drawn(&plan(&s).unwrap()).unwrap();
    let rings = |g: &fantasymapcraft_geom::MultiPolygon| -> Vec<Vec<[f64; 2]>> {
        g.rings().map(|r| r.points().iter().map(|p| [p.x as f64 / 1024.0, p.y as f64 / 1024.0]).collect()).collect()
    };
    let walls: Vec<_> = drawn.walls.iter().map(|(_, _, g)| rings(g)).collect();
    let paths = paths_of(&s, CoreKind::BattleWalls);
    let mut seen = 0;
    for (i, j) in (0..80).flat_map(|i| (0..80).map(move |j| (i, j))) {
        let p = [600.3 + f64::from(i), 24.3 + f64::from(j)];
        if walls.iter().any(|w| covered(w, p)) {
            seen += 1;
            assert!(paths.iter().any(|(_, rings)| covered(rings, p)), "bare at {p:?}");
        }
    }
    assert!(seen > 500, "the corner is in view: {seen}");
}

/// A locked door is drawn with its plate (D263 4a): over its middle a locked door paints a colour a shut one does
/// not, and set shut again the plate goes.
#[test]
fn a_locked_door_shows_its_plate_and_a_shut_one_none() {
    use fantasymapcraft_tools::rooms::seen;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"battle"}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0),"floor":"flagstone"}));
    let west = plan(&s).unwrap().walls.iter().find(|w| w.a.x == 0 && w.b.x == 0).unwrap().id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":west,"at":96.0})).value["opening"].clone();
    let middle = |s: &Session| {
        let view = seen(s.map().unwrap()).unwrap();
        let o = view.openings.iter().find(|o| json!(o.id) == door).unwrap();
        let w = view.walls.iter().find(|w| w.id == o.wall).unwrap();
        let t = (o.at + o.width / 2.0) / w.length();
        [w.a[0] + (w.b[0] - w.a[0]) * t, w.a[1] + (w.b[1] - w.a[1]) * t]
    };
    let paints = |s: &Session| {
        let m = middle(s);
        paths_of(s, CoreKind::BattleOpenings).into_iter().filter(|(_, rings)| covered(rings, m)).map(|(p, _)| p).collect::<Vec<_>>()
    };
    let shut = paints(&s);
    assert!(!shut.is_empty(), "the shut door is drawn over its middle");
    run(&r, &mut s, "battle.set_opening", json!({"opening":door,"state":"locked"}));
    let locked = paints(&s);
    let plate: Vec<_> = locked.iter().filter(|p| !shut.contains(p)).collect();
    assert!(!plate.is_empty(), "the locked door paints its plate over its middle: shut {shut:?}, locked {locked:?}");
    run(&r, &mut s, "battle.set_opening", json!({"opening":door,"state":"closed"}));
    assert_eq!(paints(&s), shut, "shut again, the plate goes");
}

/// A new Battle map is 30 by 20 cells, or the cells asked, its edges on its cells' lattice, on the look's stone, which
/// its floors cover (D263 6a), or on grass (D338); `map.set_ground` changes it in one undo step, and other kinds refuse cells and stone.
#[test]
fn a_new_battle_map_is_its_cells_on_stone_under_its_floors() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let new = |params: Value| {
        let mut s = Session::new()
            .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
            .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
        call(&r, &mut s, "map.new", params).map(|_| s)
    };
    let cells = |s: &Session| {
        let (map, side) = (s.map().unwrap(), s.map().unwrap().cell_side());
        let e = map.meta().extent;
        for v in [e.min().x, e.min().y, e.max().x, e.max().y] {
            assert_eq!(v.rem_euclid(side), 0, "every edge on the cells' lattice");
        }
        ((e.max().x - e.min().x) / side, (e.max().y - e.min().y) / side)
    };
    let mut s = new(json!({"kind":"battle"})).unwrap();
    assert_eq!(cells(&s), (30, 20), "a new Battle map's size");
    assert_eq!(cells(&new(json!({"kind":"battle","cells":[7, 5]})).unwrap()), (7, 5), "an odd size too");
    for bad in [
        json!({"kind":"world","cells":[7, 5]}),
        json!({"kind":"battle","cells":[7, 5],"half_extent_mu":512}),
        json!({"kind":"battle","cells":[7, 5],"shape":"a4"}),
        json!({"kind":"battle","cells":[0, 5]}),
        json!({"kind":"battle","cells":[7, 1025]}),
    ] {
        assert!(new(bad.clone()).is_err(), "{bad}");
    }
    // Stone under a room's floor and round it.
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0),"floor":"flagstone"}));
    let ground =
        |s: &Session, p: [f64; 2]| paths_of(s, CoreKind::BattleGround).into_iter().filter(|(_, rings)| covered(rings, p)).map(|(paint, _)| paint).next_back();
    let (outside, inside) = ([-400.0, -300.0], [128.0, 128.0]);
    let stone = ground(&s, outside).expect("stone round the room");
    assert_eq!(ground(&s, inside), Some(stone), "and under it");
    let floor = paths_of(&s, CoreKind::BattleFloors).into_iter().filter(|(_, rings)| covered(rings, inside)).map(|(paint, _)| paint).next_back();
    assert!(floor.is_some_and(|f| f != stone), "the floor covers the stone in a colour of its own: {floor:?}, {stone:?}");
    let before = hash(&s);
    run(&r, &mut s, "map.set_ground", json!({"cover":"bare"}));
    assert_eq!(ground(&s, outside), None, "bared");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo step puts the stone back");
    // Outdoors it lies on grass from the start, or later, which is drawn as grass that is painted on it, tufts and all; a plain step to undo.
    let outdoors = new(json!({"kind":"battle","ground":"grass"})).unwrap();
    let green = ground(&outdoors, outside).expect("grass");
    assert_ne!(green, stone);
    run(&r, &mut s, "map.set_ground", json!({"cover":"grass"}));
    assert_eq!((ground(&s, outside), ground(&s, inside)), (Some(green), Some(green)));
    let painted = |s: &Session| paths_of(s, CoreKind::BattleGround).len();
    assert!(painted(&s) > 1, "with its tufts");
    let described = run(&r, &mut s, "map.describe", json!({})).value;
    assert_eq!(described["ground"], "grass", "{described}");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!((hash(&s), ground(&s, outside)), (before, Some(stone)), "and the rock again");
    for bad in [json!({"kind":"city","ground":"grass"}), json!({"kind":"world","ground":"stone"}), json!({"kind":"battle","ground":"bare"})] {
        assert!(new(bad.clone()).is_err(), "{bad}");
    }
    let mut town = Session::new();
    call(&r, &mut town, "map.new", json!({"kind":"city"})).unwrap();
    assert!(call(&r, &mut town, "map.set_ground", json!({"cover":"stone"})).is_err(), "stone is a Battle map's");
}

/// A plank floor's joints stand on the map's lattice, not the room's (review of #887): a room grown westwards draws the
/// boards of the ground it had as before, point for point.
#[test]
fn growing_a_plank_room_moves_none_of_its_boards() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"battle"}));
    let top = |s: &Session, p: [f64; 2]| paths_of(s, CoreKind::BattleFloors).into_iter().rev().find(|(_, rings)| covered(rings, p)).map(|(paint, _)| paint);
    let probes: Vec<[f64; 2]> = (0..40).flat_map(|i| (0..12).map(move |j| [20.0 + 11.7 * f64::from(i), 10.0 + 19.3 * f64::from(j)])).collect();
    let small = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 512.0, 256.0),"floor":"planks"})).value["room"].clone();
    let before: Vec<_> = probes.iter().map(|&p| top(&s, p)).collect();
    run(&r, &mut s, "history.undo", json!({}));
    let grown = run(&r, &mut s, "battle.room", json!({"corners":rect(-320.0, 0.0, 512.0, 256.0),"floor":"planks"})).value["room"].clone();
    assert_eq!(small, grown, "the same room, so the same seed");
    let after: Vec<_> = probes.iter().map(|&p| top(&s, p)).collect();
    let mut kinds: Vec<_> = Vec::new();
    for p in before.iter().flatten() {
        if !kinds.contains(&p) {
            kinds.push(p);
        }
    }
    assert!(kinds.len() >= 3, "boards in three shades and gaps: {before:?}");
    assert_eq!(before, after, "every board where it was");
}

/// A click on a door's drawing away from its wall finds the door, not its room (review of #885): a Delete there
/// takes the door alone, and a click in the room's middle still finds the room.
#[test]
fn a_click_on_a_doors_leaf_away_from_its_wall_finds_the_door_and_delete_takes_it_alone() {
    use fantasymapcraft_tools::rooms::{Found, seen};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(256.0, 64.0, 512.0, 192.0)}));
    let shared = plan(&s).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":shared,"at":32.0})).value["opening"].as_u64().unwrap();
    let cell = s.map().unwrap().cell_side() as f64 / 1024.0;
    let view = seen(s.map().unwrap()).unwrap();
    let (o, w) = view.opening(door).unwrap();
    // The middle of the door, and a point most of its width from the wall, into the hall (west of the wall).
    let t = (o.at + o.width / 2.0) / w.length();
    let middle = [w.a[0] + (w.b[0] - w.a[0]) * t, w.a[1] + (w.b[1] - w.a[1]) * t];
    let leaf = [middle[0] - o.width * 0.8, middle[1]];
    assert!(o.width * 0.8 > cell / 3.0, "the point is farther from the wall than a click's reach");
    assert_eq!(view.found_at(leaf, cell / 3.0), Some(Found::Opening(door)));
    assert!(matches!(view.found_at([64.0, 128.0], cell / 3.0), Some(Found::Room(_))), "the room's middle finds the room");
    let rooms = plan(&s).unwrap().rooms.len();
    run(&r, &mut s, "battle.delete", json!({"opening":door}));
    let after = plan(&s).unwrap();
    assert!(after.openings.is_empty() && after.rooms.len() == rooms, "the door goes, every room stays");
}

/// Locking the Openings layer protects its doors and locking Floors its rooms, though the plan lies in Walls
/// (review of #885): each edit of theirs is refused, changing nothing, and is taken once the layer is unlocked.
#[test]
fn a_locked_openings_or_floors_layer_refuses_the_edits_drawn_in_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let room = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)})).value["room"].as_u64().unwrap();
    let wall = plan(&s).unwrap().walls[0].id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":wall,"at":32.0})).value["opening"].as_u64().unwrap();
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.openings","on":true}));
    let before = plan(&s);
    for (tool, p) in [
        ("battle.opening", json!({"wall":wall,"at":128.0})),
        ("battle.slide", json!({"opening":door,"at":96.0})),
        ("battle.set_opening", json!({"opening":door,"state":"open"})),
        ("battle.delete", json!({"opening":door})),
    ] {
        assert!(call(&r, &mut s, tool, p.clone()).is_err(), "{tool} {p} with Openings locked");
    }
    assert_eq!(plan(&s), before, "nothing changed");
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.openings","on":false}));
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.floors","on":true}));
    for (tool, p) in [
        ("battle.room", json!({"corners":rect(512.0, 0.0, 768.0, 256.0)})),
        ("battle.delete", json!({"room":room})),
        ("battle.cut", json!({"room":room,"outline":rect(128.0, 128.0, 384.0, 384.0)})),
        ("battle.split", json!({"room":room,"line":[[128.0, -64.0], [128.0, 320.0]]})),
        ("battle.move_corner", json!({"from":[0.0, 0.0],"to":[-64.0, 0.0]})),
        ("battle.merge", json!({"room":room,"with":room})),
    ] {
        assert!(call(&r, &mut s, tool, p.clone()).is_err(), "{tool} {p} with Floors locked");
    }
    assert_eq!(plan(&s), before, "nothing changed");
    // The door's own edits are free again with Openings unlocked.
    run(&r, &mut s, "battle.slide", json!({"opening":door,"at":96.0}));
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.floors","on":false}));
    run(&r, &mut s, "battle.delete", json!({"room":room}));
}

/// A locked Openings layer keeps its doors and windows from room and wall edits too (review of #885): deleting a room
/// or a freestanding wall that holds one is refused, changing nothing; an edit that leaves every door where it stands
/// (a room drawn against a wall with a door, which splits that wall) is taken.
#[test]
fn a_locked_openings_layer_refuses_room_and_wall_edits_that_would_move_or_take_its_doors() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let room = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)})).value["room"].as_u64().unwrap();
    let east = plan(&s).unwrap().walls.iter().find(|w| w.a.x == w.b.x && w.a.x > 0).unwrap().id;
    run(&r, &mut s, "battle.opening", json!({"wall":east,"at":16.0}));
    let free = run(&r, &mut s, "battle.wall", json!({"steps":[[600, 0], [600, 256]]})).value["walls"][0].as_u64().unwrap();
    run(&r, &mut s, "battle.opening", json!({"wall":free,"at":64.0,"kind":"window"}));
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.openings","on":true}));
    let before = plan(&s);
    for (tool, p) in [("battle.delete", json!({"room":room})), ("battle.delete", json!({"wall":free}))] {
        let e = call(&r, &mut s, tool, p.clone()).err().unwrap_or_else(|| panic!("{tool} {p} with Openings locked"));
        assert!(e.error.message().english().contains("Openings layer is locked"), "{}", e.error.message().english());
        assert_eq!(plan(&s), before, "{tool} {p} changed nothing");
    }
    // A room against the east wall splits it, the door staying where it stands.
    run(&r, &mut s, "battle.room", json!({"corners":rect(256.0, 128.0, 512.0, 384.0)}));
    let after = plan(&s).unwrap();
    assert_eq!(after.openings.len(), 2);
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.openings","on":false}));
    run(&r, &mut s, "battle.delete", json!({"wall":free}));
}

/// A locked Openings layer keeps its doors from joins, cuts and corner moves too (review of #885, B8): a join that
/// takes the wall a door is in, a cut over a door's wall and a corner move that carries a door's wall are each
/// refused, changing nothing; a cut that leaves every door where it stands is taken.
#[test]
fn a_locked_openings_layer_refuses_joins_cuts_and_corner_moves_that_would_move_or_take_its_doors() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let west = run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)})).value["room"].as_u64().unwrap();
    let east = run(&r, &mut s, "battle.room", json!({"corners":rect(256.0, 0.0, 512.0, 256.0)})).value["room"].as_u64().unwrap();
    let shared = plan(&s).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    run(&r, &mut s, "battle.opening", json!({"wall":shared,"at":96.0}));
    // A door in the middle of the east room's east wall, from y 96 to 160 whichever way the wall runs.
    let far = plan(&s).unwrap().walls.iter().find(|w| w.a.x == w.b.x && w.a.x == 128).unwrap().id;
    run(&r, &mut s, "battle.opening", json!({"wall":far,"at":96.0}));
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.openings","on":true}));
    let before = plan(&s);
    for (tool, p) in [
        ("battle.merge", json!({"room":west,"with":east})),
        ("battle.cut", json!({"room":east,"outline":rect(448.0, 64.0, 576.0, 192.0)})),
        ("battle.move_corner", json!({"from":[256.0, 0.0],"to":[288.0, 0.0]})),
    ] {
        let e = call(&r, &mut s, tool, p.clone()).err().unwrap_or_else(|| panic!("{tool} {p} with Openings locked"));
        assert!(e.error.message().english().contains("Openings layer is locked"), "{tool}: {}", e.error.message().english());
        assert_eq!(plan(&s), before, "{tool} {p} changed nothing");
    }
    // A cut that splits the east wall but leaves its door where it stands is taken.
    run(&r, &mut s, "battle.cut", json!({"room":east,"outline":rect(448.0, 192.0, 576.0, 320.0)}));
    assert_eq!(plan(&s).unwrap().openings.len(), 2);
}

/// A slanted wall split under a door moves the door's drawn end by rounding (its lengths are whole sub-cells, rounded
/// down), so a locked Openings layer refuses the split, the plan as it was (review of #885): what it compares is where
/// the renderer draws each gap, to the quantum.
#[test]
fn a_locked_openings_layer_refuses_a_split_of_a_slanted_wall_that_moves_its_doors_drawing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let slant = run(&r, &mut s, "battle.wall", json!({"steps":[[0, 0], [1000, 1000]]})).value["walls"][0].as_u64().unwrap();
    run(&r, &mut s, "battle.opening", json!({"wall":slant,"at":0.0,"width":400.0}));
    // Unlocked, the split is made and the door's drawn end is not where it was.
    let ends = |s: &Session| {
        let p = plan(s).unwrap();
        p.openings.iter().map(|o| fantasymapcraft_battle::stored::opening_ends(&p, o).unwrap()).collect::<Vec<_>>()
    };
    let drawn = ends(&s);
    run(&r, &mut s, "battle.wall", json!({"steps":[[300, 0], [300, 300]]}));
    assert_eq!(plan(&s).unwrap().walls.len(), 3, "the slanted wall is split where the new one ends");
    assert_ne!(ends(&s), drawn, "the split moves the door's drawing");
    run(&r, &mut s, "history.undo", json!({}));
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.openings","on":true}));
    let before = plan(&s);
    let Err(e) = call(&r, &mut s, "battle.wall", json!({"steps":[[300, 0], [300, 300]]})) else { panic!("refused with Openings locked") };
    assert!(e.error.message().english().contains("Openings layer is locked"), "{}", e.error.message().english());
    assert_eq!(plan(&s), before, "nothing changed");
}

/// A room drawn on the side of a freestanding wall that turns its door round (the drawing swings into the room on its
/// wall's left) changes how the door is drawn though its gap stays where it was, so a locked Openings layer refuses
/// it, the plan as it was (review of #885): the turn is compared through the renderer's own `derive::opening_turn`.
#[test]
fn a_locked_openings_layer_refuses_a_room_that_would_turn_a_door_round() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let wall = run(&r, &mut s, "battle.wall", json!({"steps":[[0, 0], [256, 0]]})).value["walls"][0].as_u64().unwrap();
    run(&r, &mut s, "battle.opening", json!({"wall":wall,"at":64.0}));
    let turns = |s: &Session| {
        let drawn = fantasymapcraft_battle::stored::drawn(&plan(s).unwrap()).unwrap();
        drawn.gaps.iter().map(|g| (g.id, fantasymapcraft_derive::opening_turn(g))).collect::<Vec<_>>()
    };
    let ends = |s: &Session| {
        let p = plan(s).unwrap();
        p.openings.iter().map(|o| fantasymapcraft_battle::stored::opening_ends(&p, o).unwrap()).collect::<Vec<_>>()
    };
    let (turned, at) = (turns(&s), ends(&s));
    // Unlocked, the room is drawn below the wall: the gap stays, the drawing turns round.
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)}));
    assert_eq!(ends(&s), at, "the gap stays where it was");
    assert_ne!(turns(&s), turned, "the door's drawing turns round into the room");
    run(&r, &mut s, "history.undo", json!({}));
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.openings","on":true}));
    let before = plan(&s);
    let Err(e) = call(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)})) else { panic!("refused with Openings locked") };
    assert!(e.error.message().english().contains("Openings layer is locked"), "{}", e.error.message().english());
    assert_eq!(plan(&s), before, "nothing changed");
}

/// A tile that holds part of a door's drawing but not its gap draws the door as the whole map does (review of #885):
/// the drawing (here an open door's leaf, swung into the hall) is culled by its own reach, not the gap's bounds.
#[test]
fn a_tile_beside_a_doors_gap_draws_the_door_as_the_whole_map_does() {
    use fantasymapcraft_geom::{GridPoint, GridRect};
    let s = hall_and_corridor(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap());
    let (whole, _) = drawn(&s, CoreKind::BattleOpenings);
    assert!(!whole.is_empty(), "the whole map draws the door");
    // The door is on the shared wall, x = 256 map units from y = 64 to 192; the tile lies in the hall beside that
    // wall, more than the gap's half thickness from it.
    let cell = s.map().unwrap().cell_side();
    let q = |mu: f64| (mu * 1024.0) as i64;
    let tile = GridRect::new(GridPoint::new(q(256.0) - cell * 3 / 4, q(64.0)), GridPoint::new(q(256.0) - cell / 4, q(192.0)));
    let (beside, _) = drawn_in(&s, CoreKind::BattleOpenings, tile);
    assert_eq!(beside, whole, "the tile beside the gap draws the door as the whole map does");
}

/// Which way an opening's drawing faces (the swing bug of B0 was seen only in a picture): on every outer wall of two
/// rooms, running every way, an open door's leaf and a secret door's mark lie on the side of the wall its room is
/// on, never outside.
#[test]
fn an_open_doors_leaf_and_a_secret_doors_mark_face_into_the_room() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"battle"}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 512.0, 512.0)}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(512.0, 128.0, 1024.0, 384.0),"material":"timber"}));
    let outer: Vec<_> = plan(&s).unwrap().walls.iter().filter(|w| w.left.is_some() != w.right.is_some()).cloned().collect();
    let runs: std::collections::BTreeSet<(i64, i64)> = outer.iter().map(|w| ((w.b.x - w.a.x).signum(), (w.b.y - w.a.y).signum())).collect();
    assert_eq!(runs.len(), 4, "outer walls running each way: {runs:?}");
    // Each in the middle of its wall, a cell wide, so no other is near it.
    let (sub_mu, cell) = (plan(&s).unwrap().sub_quanta() as f64 / 1024.0, s.map().unwrap().cell_side() as f64 / 1024.0);
    for (i, w) in outer.iter().enumerate() {
        let (kind, state) = if i % 2 == 0 { ("door", "open") } else { ("secret_door", "closed") };
        let len = (((w.b.x - w.a.x).pow(2) + (w.b.y - w.a.y).pow(2)) as f64).sqrt() * sub_mu;
        run(&r, &mut s, "battle.opening", json!({"wall":w.id,"at":(len - cell) / 2.0,"width":cell,"kind":kind,"state":state}));
    }
    drawn_on(&s, |_, w| w.left.is_some());
}

/// An opening faces the side it is told to, on a wall between two rooms and on an outer one, whichever way the wall runs, and turns when told
/// again; battle.describe gives back a point on that side, and a point in line with the wall is refused.
#[test]
fn a_door_is_drawn_on_the_side_it_is_told_to_face_and_turns() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"battle"}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 512.0, 512.0)}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(512.0, 0.0, 1024.0, 512.0)}));
    let east_and_south = |x: f64, y: f64| [[x + 40.0, y], [x, y + 40.0]];
    let west_and_north = |x: f64, y: f64| [[x - 40.0, y], [x, y - 40.0]];
    let sub_mu = plan(&s).unwrap().sub_quanta() as f64 / 1024.0;
    let mut doors = Vec::new();
    for w in plan(&s).unwrap().walls {
        let middle = [(w.a.x + w.b.x) as f64 / 2.0 * sub_mu, (w.a.y + w.b.y) as f64 / 2.0 * sub_mu];
        let upright = usize::from(w.a.x != w.b.x);
        let to = east_and_south(middle[0], middle[1])[upright];
        let len = ((w.b.x - w.a.x).abs() + (w.b.y - w.a.y).abs()) as f64 * sub_mu;
        let params = json!({"wall":w.id,"at":(len - 64.0) / 2.0,"kind":"door","state":"open","toward":to});
        doors.push((run(&r, &mut s, "battle.opening", params).value["opening"].as_u64().unwrap(), west_and_north(middle[0], middle[1])[upright], middle));
    }
    let refused = |s: &mut Session, p: Value| call(&r, s, "battle.set_opening", p).unwrap_err().error.message().english();
    let faces = |s: &mut Session, more: bool| {
        // East and south are the left of a wall that runs up or to the right.
        drawn_on(s, |_, w| (w.b.x > w.a.x || w.b.y < w.a.y) == more);
        for o in run(&r, s, "battle.describe", json!({})).value["openings"].as_array().unwrap() {
            let (_, _, m) = doors.iter().find(|(id, ..)| Some(*id) == o["opening"].as_u64()).unwrap();
            let off = o["toward"][0].as_f64().unwrap() - m[0] + o["toward"][1].as_f64().unwrap() - m[1];
            assert_eq!(off > 0.0, more, "{o}");
        }
    };
    faces(&mut s, true);
    for (id, to, middle) in &doors {
        assert!(refused(&mut s, json!({"opening":id,"toward":middle})).contains("in line with the wall"));
        run(&r, &mut s, "battle.set_opening", json!({"opening":id,"toward":to}));
    }
    faces(&mut s, false);
    assert!(refused(&mut s, json!({"opening":doors[0].0,"toward":doors[0].1})).contains("already"));
}

/// Every opening's leaf or mark is drawn on the side of its wall that `left` tells, and nothing of it on the other.
fn drawn_on(s: &Session, left: impl Fn(&fantasymapcraft_doc::PlanOpening, &fantasymapcraft_doc::PlanWall) -> bool) {
    use fantasymapcraft_derive::*;
    let stored = plan(s).unwrap();
    let q = stored.sub_quanta() as f64;
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let built =
        build_display_list(view, s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress))
            .unwrap();
    let mut points = Vec::new();
    fn walk(items: &[Item], out: &mut Vec<(f64, f64)>) {
        for item in items {
            match item {
                Item::Path { geom, .. } => out.extend(geom.rings().flat_map(|r| r.points().iter().map(|p| (p.x as f64, p.y as f64)))),
                Item::Group { items, .. } => walk(items, out),
                _ => {}
            }
        }
    }
    for item in built.list.items() {
        if let Item::Group { layer: CoreKind::BattleOpenings, items, .. } = item {
            walk(items, &mut points);
        }
    }
    for o in &stored.openings {
        let w = stored.walls.iter().find(|w| w.id == o.host).unwrap();
        let (ax, ay, bx, by) = (w.a.x as f64 * q, w.a.y as f64 * q, w.b.x as f64 * q, w.b.y as f64 * q);
        let len = ((bx - ax) * (bx - ax) + (by - ay) * (by - ay)).sqrt();
        let (ux, uy) = ((bx - ax) / len, (by - ay) / len);
        let mid = (o.at as f64 + o.width as f64 / 2.0) * q;
        let (mx, my) = (ax + ux * mid, ay + uy * mid);
        let width = o.width as f64 * q;
        // `battle`'s left normal, (−dy, dx): positive across it is the wall's left.
        let room_left = left(o, w);
        let (mut inward, mut outward) = (0, 0);
        for &(x, y) in &points {
            let (along, across) = ((x - mx) * ux + (y - my) * uy, (x - mx) * -uy + (y - my) * ux);
            // Beyond the wall's thickness and the gap's fill, within the opening's reach.
            if along.abs() <= width && across.abs() > 6.0 * q && across.abs() <= 1.5 * width {
                if (across > 0.0) == room_left { inward += 1 } else { outward += 1 }
            }
        }
        assert!(inward > 0 && outward == 0, "opening {} ({:?}): {inward} points on its side, {outward} on the other", o.id, o.kind);
    }
}

/// Every path the list for `region` draws in `core`, with its paint, written out.
fn paths_in(s: &Session, region: fantasymapcraft_geom::GridRect, core: CoreKind) -> Vec<String> {
    use fantasymapcraft_derive::*;
    fn walk(items: &[Item], out: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Path { geom, paint, .. } => out.push(format!("{geom:?} {paint:?}")),
                Item::Group { items, .. } => walk(items, out),
                _ => {}
            }
        }
    }
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let built =
        build_display_list(view, s.look().unwrap(), Lod::FULL, region, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let mut out = Vec::new();
    for item in built.list.items() {
        if let Item::Group { layer, items, .. } = item
            && *layer == core
        {
            walk(items, &mut out);
        }
    }
    out
}

/// A tile draws a room's flagstones, planks, shadows and walls exactly as the whole map does (each seeded per room,
/// worked out from the whole plan): every path a tile's list holds in Floors and Walls is one the whole list holds.
#[test]
fn a_tile_draws_the_floors_shadows_and_walls_the_whole_map_draws() {
    use fantasymapcraft_geom::{GridPoint, GridRect};
    let s = hall_and_corridor(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap());
    let paths = |region: GridRect, core: CoreKind| paths_in(&s, region, core);
    let whole = s.map().unwrap().meta().extent;
    let q = |mu: f64| (mu * 1024.0) as i64;
    let tile = GridRect::new(GridPoint::new(q(64.0), q(64.0)), GridPoint::new(q(192.0), q(192.0)));
    for core in [CoreKind::BattleFloors, CoreKind::BattleWalls] {
        let (all, part) = (paths(whole, core), paths(tile, core));
        assert!(part.len() > 1, "{core:?}: the tile draws the hall's detail");
        assert!(part.iter().all(|p| all.contains(p)), "{core:?}: every path of the tile is the whole map's");
    }
}

/// A shadow stays out of every doorway of a wall whose openings overlap, though the one that starts last ends first
/// (review of #900).
#[test]
fn overlapping_doorways_let_the_light_through_to_the_farther_jamb() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    let north = plan(&s).unwrap().walls.iter().find(|w| w.a.y == 0 && w.b.y == 0).unwrap().id;
    run(&r, &mut s, "battle.opening", json!({"wall":north,"at":128.0,"width":256.0,"kind":"arch"}));
    run(&r, &mut s, "battle.opening", json!({"wall":north,"at":192.0,"width":64.0,"kind":"arch"}));
    let dark = |p: [f64; 2]| {
        let clear = |paint: &fantasymapcraft_derive::Paint| matches!(paint, fantasymapcraft_derive::Paint::Solid(c) if c.0[3] < 255);
        paths_of(&s, CoreKind::BattleWalls).iter().any(|(paint, rings)| clear(paint) && covered(rings, p))
    };
    // Just inside the wall's face, across both and beside them.
    assert!([130.3, 200.3, 300.3, 380.3].into_iter().all(|x| !dark([x, 12.3])));
    assert!(dark([100.3, 12.3]) && dark([420.3, 12.3]));
}

/// Draws an area of ground of `kind`, its corners at `corners`, and gives its result.
fn area(r: &Registry, s: &mut Session, kind: &str, corners: Value) -> Outcome {
    run(r, s, "surface.draw", json!({"kind":kind,"outline":corners}))
}

/// Where an area of ground goes (R7 B1): wholly inside rooms, across the wall between two as well, on their floors;
/// any other under the rooms, water in the layer of water (D338), the ones over it counted and said; the layer named wins. A town's kinds are refused on a
/// Battle map and its own in a town, and no refusal changes the map.
#[test]
fn ground_drawn_inside_rooms_lies_on_their_floors_and_any_other_under_them() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    run(&r, &mut s, "battle.room", json!({"corners":rect(512.0, 0.0, 768.0, 512.0),"floor":"planks"}));
    let said_under = |out: &Outcome| out.notices.iter().filter(|n| n.english().starts_with("It lies under")).count();
    let outcome = |out: &Outcome| (out.value["core"].clone(), out.value["rooms"].as_array().unwrap().len(), said_under(out));
    for (corners, core, rooms, said) in [
        (rect(128.0, 128.0, 256.0, 256.0), "battle.floors", 1, 0),
        (rect(448.0, 128.0, 640.0, 256.0), "battle.floors", 2, 0),
        (rect(-128.0, 128.0, 256.0, 256.0), "battle.water", 1, 1),
        (rect(-256.0, -256.0, 1024.0, 768.0), "battle.water", 2, 1),
        (rect(-256.0, 128.0, -128.0, 256.0), "battle.water", 0, 0),
    ] {
        let out = area(&r, &mut s, "water", corners.clone());
        assert_eq!(outcome(&out), (json!(core), rooms, said), "{corners}");
    }
    assert_eq!(outcome(&area(&r, &mut s, "pit", rect(-128.0, 128.0, 256.0, 256.0))), (json!("battle.ground"), 1, 1));
    let over = run(&r, &mut s, "surface.draw", json!({"kind":"pit","outline":rect(-128.0, 128.0, 256.0, 256.0),"core":"battle.floors"}));
    assert_eq!(outcome(&over), (json!("battle.floors"), 1, 0));
    let before = s.map().unwrap().semantic_hash();
    for bad in [json!({"kind":"garden"}), json!({"kind":"quay"}), json!({"kind":"water","core":"city.water"}), json!({"kind":"pit","core":"battle.walls"})] {
        let mut params = bad.clone();
        params["outline"] = rect(0.0, 0.0, 64.0, 64.0);
        assert!(call(&r, &mut s, "surface.draw", params).is_err(), "{bad}");
    }
    assert_eq!(s.map().unwrap().semantic_hash(), before);
    let mut town = Session::new();
    run(&r, &mut town, "map.new", json!({"kind":"city"}));
    assert!(call(&r, &mut town, "surface.draw", json!({"kind":"pit","outline":rect(0.0, 0.0, 64.0, 64.0)})).is_err());
}

/// An area's corners stand where a room's do: one drawn a little off a room's corners covers its ground exactly.
#[test]
fn an_areas_corners_go_to_the_plans_lattice() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    let id = area(&r, &mut s, "grass", rect(0.4, -0.7, 511.2, 512.9)).value["ids"]["object"].as_u64().unwrap();
    let map = s.map().unwrap();
    let Payload::Surface(grass) = map.object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap().payload() else { panic!("an area") };
    let floors = fantasymapcraft_battle::stored::drawn(&plan(&s).unwrap()).unwrap().floors;
    assert_eq!(grass.area, floors[0].2);
}

/// Every kind of ground is drawn over the floor it lies on, each in paints of its own, water darker at its bank than in
/// its middle and a pit darker under its upper left rim than at its lower right; and a tile draws what the whole map
/// draws, its patterns, bands and edges included, and not the whole map's.
#[test]
fn each_ground_is_drawn_in_its_own_paints_and_a_tile_draws_the_whole_maps() {
    use fantasymapcraft_geom::{GridPoint, GridRect};
    let r = fantasymapcraft_tools::registry().unwrap();
    let light = |paint: &fantasymapcraft_derive::Paint| match paint {
        fantasymapcraft_derive::Paint::Solid(c) => c.0[..3].iter().map(|v| u32::from(*v)).sum::<u32>(),
        _ => panic!("a solid paint"),
    };
    let mut middles: Vec<String> = Vec::new();
    for kind in ["flagstone", "planks", "dirt", "grass", "water", "pit"] {
        let mut s = one_room(&r, "stone");
        // Twelve cells, in and out of the room.
        run(&r, &mut s, "surface.draw", json!({"kind":kind,"outline":rect(64.0, 64.0, 832.0, 832.0),"core":"battle.floors"}));
        let map = s.map().unwrap();
        let id = map.objects().iter().find(|o| matches!(o.payload(), Payload::Surface(_))).unwrap().id();
        let paths = paths_of(&s, CoreKind::BattleFloors);
        let first = paths.iter().position(|(_, rings)| rings.iter().flatten().any(|p| p[0] > 800.0)).unwrap();
        // The last is the edge, a line round the same shape.
        let top = |p: [f64; 2]| paths[first..paths.len() - 1].iter().filter(|(_, rings)| covered(rings, p)).map(|(paint, _)| light(paint)).next_back().unwrap();
        // What is over the area, where no stone, board or tuft may be: many points, so each paint shows.
        let mut paints: Vec<String> = paths[first..].iter().map(|(paint, _)| format!("{paint:?}")).collect();
        paints.sort();
        paints.dedup();
        assert!(!middles.contains(&paints.concat()), "{kind} has paints of its own ({id:?})");
        middles.push(paints.concat());
        if kind == "pit" {
            assert!(top([68.3, 68.3]) < top([828.3, 828.3]), "darkest under the rim the light comes over");
        }
        let q = |mu: f64| (mu * 1024.0) as i64;
        let tile = GridRect::new(GridPoint::new(q(600.0), q(600.0)), GridPoint::new(q(700.0), q(700.0)));
        let (all, part) = (paths_in(&s, map.meta().extent, CoreKind::BattleFloors), paths_in(&s, tile, CoreKind::BattleFloors));
        assert!(part.iter().all(|p| all.contains(p)), "{kind}: every path of the tile is the whole map's");
        assert!(part.len() >= 2, "{kind}: drawn with its edge");
        if matches!(kind, "flagstone" | "planks" | "dirt" | "grass") {
            assert!(part.len() < all.len(), "{kind}: only the blocks the tile shows");
        }
    }
}

/// Grass on a Battle map is the look's green, not a stand-in for one (D314). Its tufts stand out from it more than one board of a
/// timber floor does from the others: to who sees no red or no green they tell the two apart (D327).
#[test]
fn grass_is_the_looks_own_green() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    run(&r, &mut s, "surface.draw", json!({"kind":"grass","outline":rect(576.0, 0.0, 832.0, 512.0)}));
    let look = s.look().unwrap();
    let palette = s.packs().iter().find_map(|p| look.palette.as_ref().and_then(|id| p.palette(id))).unwrap();
    let Some(fantasymapcraft_pack::Paint::Colour(green)) = palette.paint(fantasymapcraft_pack::Role::Green) else { panic!("no green") };
    let painted = paths_of(&s, CoreKind::BattleGround).iter().any(|(paint, _)| matches!(paint, fantasymapcraft_derive::Paint::Solid(c) if c == green));
    assert!(painted && green.0[1] > green.0[0] && green.0[1] > green.0[2], "{green:?}");
    // How far the darkest and the lightest shade drawn on the ground lie from it, as shares of it.
    let reach = |s: &Session, ground: fantasymapcraft_pack::Colour| {
        let of = |c: fantasymapcraft_pack::Colour| f64::from(c.0[0]) + f64::from(c.0[1]) + f64::from(c.0[2]);
        let drawn = paths_of(s, CoreKind::BattleGround).into_iter().filter_map(|(paint, rings)| match paint {
            // What is strewn or laid: many shapes a path.
            fantasymapcraft_derive::Paint::Solid(c) if rings.len() > 4 => Some(of(c) / of(ground)),
            _ => None,
        });
        drawn.fold((1.0, 1.0), |(lo, hi): (f64, f64), share| (lo.min(share), hi.max(share)))
    };
    let (dark, light) = reach(&s, *green);
    let mut t = one_room(&r, "stone");
    run(&r, &mut t, "surface.draw", json!({"kind":"planks","outline":rect(576.0, 0.0, 832.0, 512.0)}));
    let Some(fantasymapcraft_pack::Paint::Colour(planks)) = palette.paint(fantasymapcraft_pack::Role::Planks) else { panic!("no planks") };
    let (dark_board, light_board) = reach(&t, *planks);
    assert!(dark < dark_board && light > light_board, "tufts {dark} to {light}, boards {dark_board} to {light_board}");
}

/// A pit in two parts a quarter of a cell apart: the paler floor of one, moved away from the light, reaches into the
/// other, in a tile that shows only that one as in the whole map (review of #901).
#[test]
fn a_tile_over_one_part_of_a_pit_shades_it_as_the_whole_map_does() {
    use fantasymapcraft_geom::{GridPoint, GridRect};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    // Two squares, joined by a line gone along both ways.
    area(&r, &mut s, "pit", json!([[64, 64], [128, 64], [128, 128], [144, 144], [160, 144], [160, 160], [144, 160], [144, 144], [128, 128], [64, 128]]));
    let at = |mu: i64| GridPoint::new(mu * 1024, mu * 1024);
    let over = |region| -> Vec<String> {
        let paths = paths_over(&s, region, CoreKind::BattleFloors);
        paths.iter().filter(|(_, rings)| covered(rings, [148.3, 148.3])).map(|(paint, _)| format!("{paint:?}")).collect()
    };
    assert_eq!(over(GridRect::new(at(147), at(149))), over(s.map().unwrap().meta().extent));
}

/// `battle.restyle` (R7 B2): one wall of a room turned timber alone, its door where it was; a room's floor; a room's
/// floor and all its walls; each one undo step. What is already so, or asked of the wrong thing, is refused and changes
/// nothing; a locked Floors layer keeps the floors, not the walls.
#[test]
fn a_wall_is_restyled_alone_with_its_door_and_a_room_with_its_floor() {
    use fantasymapcraft_doc::{FloorKind, WallMaterial};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    let north = plan(&s).unwrap().walls.iter().find(|w| w.a.y == 0 && w.b.y == 0).unwrap().id;
    run(&r, &mut s, "battle.opening", json!({"wall":north,"at":128.0,"width":64.0,"kind":"door"}));
    let before = plan(&s).unwrap();
    let hash = s.map().unwrap().semantic_hash();
    let timber = |s: &Session| -> Vec<u64> { plan(s).unwrap().walls.iter().filter(|w| w.material == WallMaterial::Timber).map(|w| w.id).collect() };

    assert_eq!(run(&r, &mut s, "battle.restyle", json!({"wall":north,"material":"timber"})).value["restyled"], json!([north]));
    assert_eq!((timber(&s), &plan(&s).unwrap().openings), (vec![north], &before.openings));
    run(&r, &mut s, "history.undo", json!({}));
    assert_eq!(s.map().unwrap().semantic_hash(), hash);

    let room = before.rooms[0].id;
    run(&r, &mut s, "battle.restyle", json!({"room":room,"floor":"planks"}));
    assert_eq!((plan(&s).unwrap().rooms[0].floor, timber(&s).len()), (FloorKind::Planks, 0));
    run(&r, &mut s, "battle.restyle", json!({"room":room,"floor":"grass","material":"timber"}));
    assert_eq!((plan(&s).unwrap().rooms[0].floor, timber(&s).len()), (FloorKind::Grass, before.walls.len()));

    let now = s.map().unwrap().semantic_hash();
    for bad in [
        json!({"room":room,"floor":"grass","material":"timber"}),
        json!({"wall":north,"material":"timber"}),
        json!({"wall":north,"floor":"planks"}),
        json!({"room":room,"blocks":false}),
        json!({"wall":north,"room":room,"material":"stone"}),
        json!({"wall":north}),
        json!({"room":99,"floor":"dirt"}),
    ] {
        assert!(call(&r, &mut s, "battle.restyle", bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(s.map().unwrap().semantic_hash(), now);
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.floors","on":true}));
    assert!(call(&r, &mut s, "battle.restyle", json!({"room":room,"floor":"dirt"})).is_err());
    run(&r, &mut s, "battle.restyle", json!({"wall":north,"material":"stone","blocks":false}));
    let w = plan(&s).unwrap().walls.into_iter().find(|w| w.id == north).unwrap();
    assert_eq!((w.material, w.blocks), (WallMaterial::Stone, false));
}

/// The props of the map of `s`, where each stands in map units.
fn props(s: &Session) -> Vec<[f64; 2]> {
    let of = |o: &fantasymapcraft_doc::Object| match o.payload() {
        Payload::Instance { xform, .. } => Some([xform.x as f64 / 1024.0, xform.y as f64 / 1024.0]),
        _ => None,
    };
    s.map().unwrap().objects().iter().filter_map(|o| of(o)).collect()
}

/// R7 B5: rubble scattered over a room and round it stands on no wall and in no doorway, though by a window;
/// when a wall is drawn and the door goes, it makes room for the one and fills the other, in the edit's undo step.
#[test]
fn scattered_props_keep_off_walls_and_out_of_doorways_as_they_change() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    let walls = plan(&s).unwrap().walls;
    let north = walls.iter().find(|w| w.a.y == 0 && w.b.y == 0).unwrap().id;
    let south = walls.iter().find(|w| w.a.y != 0 && w.b.y == w.a.y).unwrap().id;
    let door = run(&r, &mut s, "battle.opening", json!({"wall":north,"at":192.0,"width":128.0,"kind":"double_door"})).value["opening"].as_u64().unwrap();
    run(&r, &mut s, "battle.opening", json!({"wall":south,"at":192.0,"width":128.0,"kind":"window"}));
    let lasso = json!([[-128, -128], [640, -128], [640, 640], [-128, 640]]);
    run(&r, &mut s, "scatter.fill", json!({"lasso":lasso,"mix":[{"slot":"prop.rubble"}],"spacing":0.5,"seed":3}));
    // The room's walls run at 0 and 512, ten map units thick to each side.
    let on_wall = |p: &[f64; 2]| {
        let (x, y) = (p[0], p[1]);
        let along = |v: f64| (-10.0..=522.0).contains(&v);
        let near = |v: f64| v.abs() < 10.0 || (v - 512.0).abs() < 10.0;
        (near(x) && along(y)) || (near(y) && along(x))
    };
    let within = |s: &Session, x: [f64; 2], y: [f64; 2]| props(s).iter().filter(|p| p[0] > x[0] && p[0] < x[1] && p[1] > y[0] && p[1] < y[1]).count();
    let doorway = |s: &Session| within(s, [192.0, 320.0], [-64.0, 64.0]);
    let middle = |s: &Session| within(s, [246.0, 266.0], [80.0, 500.0]);
    assert!(props(&s).len() > 100 && !props(&s).iter().any(on_wall), "{}", props(&s).len());
    assert_eq!(doorway(&s), 0);
    assert!(within(&s, [192.0, 320.0], [448.0, 576.0]) > 0, "a window is no way through");
    assert!(middle(&s) > 0);

    let before = s.map().unwrap().semantic_hash();
    run(&r, &mut s, "battle.wall", json!({"steps":[[256.0,64.0],[256.0,512.0]],"material":"stone"}));
    assert_eq!(middle(&s), 0, "what lay where the wall is went");
    run(&r, &mut s, "battle.delete", json!({"opening":door}));
    assert!(doorway(&s) > 0 && !props(&s).iter().any(on_wall), "the wall is whole: its doorway is floor again");
    run(&r, &mut s, "history.undo", json!({}));
    run(&r, &mut s, "history.undo", json!({}));
    assert_eq!(s.map().unwrap().semantic_hash(), before);
}

/// A fill reads the walls near it alone (R7's exit: joining rooms in a dungeon with a fill in each took as long as all
/// its fills together): a wall drawn far off leaves it out of the edit, one drawn in its room clears its rubble; and
/// after each, deriving it whole changes nothing, straight walls and slanted ones.
#[test]
fn a_fill_is_rearranged_by_the_walls_near_it_alone_and_stands_as_the_whole_would() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    let mut s = Session::new().with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap()).with_packs(packs);
    run(&r, &mut s, "map.new", json!({"kind":"battle","cells":[100, 40]}));
    let fills: Vec<u64> = [0.0, 2048.0]
        .iter()
        .map(|&x| {
            run(&r, &mut s, "battle.room", json!({"corners":rect(x, 0.0, x + 384.0, 384.0)}));
            let floor = json!([rect(x - 32.0, -32.0, x + 416.0, 416.0)]);
            run(&r, &mut s, "scatter.fill", json!({"polygon":floor,"mix":[{"slot":"prop.rubble"}],"spacing":0.5,"seed":3})).value["fill"].as_u64().unwrap()
        })
        .collect();
    let of = |s: &Session, fill: usize| props(s).into_iter().filter(|p| (p[0] > 1024.0) == (fill == 1)).collect::<Vec<_>>();
    let edits = [
        ("battle.wall", json!({"steps":[[2176.0,64.0],[2176.0,320.0]]})),
        ("battle.wall", json!({"steps":[[2208.0,100.0],[2390.0,330.0]]})),
        ("battle.wall", json!({"steps":[[2300.0,60.0],[2210.0,350.0]]})),
        ("battle.cut", json!({"room":2,"outline":[[2368.0,320.0],[2440.0,300.0],[2440.0,400.0],[2350.0,400.0]]})),
    ];
    for (n, (tool, p)) in edits.into_iter().enumerate() {
        let was = [of(&s, 0), of(&s, 1)];
        let out = run(&r, &mut s, tool, p);
        assert_eq!(of(&s, 0), was[0], "edit {n}: the far room's rubble stays");
        assert_ne!(of(&s, 1), was[1], "edit {n}: the rubble makes room");
        let worked = fills.iter().map(|f| out.value.to_string().contains(&format!("\"fill\":{f},"))).collect::<Vec<_>>();
        assert_eq!(worked, [false, true], "edit {n}: only the near fill is worked out: {}", out.value);
        for &fill in &fills {
            let now = s.map().unwrap().semantic_hash();
            let _ = call(&r, &mut s, "scatter.rederive", json!({"fill":fill}));
            assert_eq!(s.map().unwrap().semantic_hash(), now, "edit {n}: fill {fill} is what deriving it whole gives");
        }
    }
}

/// What a lock kept from an edit is put right by the next one beside the fill (review of #910), all of it: a wall drawn over rubble on a locked
/// layer leaves it; unlocked, a wall out of the fill's reach leaves it alone, and one at its other end has it make room for the first too.
#[test]
fn rubble_a_lock_kept_from_a_wall_makes_room_at_the_next_wall_beside_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    let mut s = Session::new().with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap()).with_packs(packs);
    run(&r, &mut s, "map.new", json!({"kind":"battle","cells":[100, 40]}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 384.0, 384.0)}));
    let fill = run(&r, &mut s, "scatter.fill", json!({"polygon":[rect(-32.0, -32.0, 416.0, 416.0)],"mix":[{"slot":"prop.rubble"}],"spacing":0.5,"seed":3}));
    let fill = fill.value["fill"].as_u64().unwrap();
    let first = props(&s);
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.props","on":true}));
    run(&r, &mut s, "battle.wall", json!({"steps":[[128.0,64.0],[128.0,320.0]]}));
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.props","on":false}));
    assert_eq!(props(&s), first, "the lock kept the rubble as it was");
    run(&r, &mut s, "battle.wall", json!({"steps":[[3000.0,64.0],[3000.0,320.0]]}));
    assert_eq!(props(&s), first, "a wall far off is nothing to it");
    run(&r, &mut s, "battle.wall", json!({"steps":[[336.0,64.0],[336.0,320.0]]}));
    let near = |s: &Session| props(s).iter().filter(|p| (p[0] - 128.0).abs() < 8.0 && p[1] > 72.0 && p[1] < 312.0).count();
    assert!(near(&s) == 0 && props(&s) != first, "the rubble makes room for the first wall");
    let now = s.map().unwrap().semantic_hash();
    let _ = call(&r, &mut s, "scatter.rederive", json!({"fill":fill}));
    assert_eq!(s.map().unwrap().semantic_hash(), now);
}

/// What files say already keeps its meaning (docs/map-format.md 4.6): a fill that keeps off `battle.floors` keeps off the areas in that layer and
/// stands in rooms all the same, though their floors are drawn there; `keep_on_land` keeps it off both.
#[test]
fn a_fill_kept_off_the_floors_layer_keeps_off_its_areas_and_not_off_rooms() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    // The room is 8 cells by 8 from the corner; the pit lies beside it, on the same layer its floor is drawn in.
    run(&r, &mut s, "surface.draw", json!({"kind":"pit","outline":rect(768.0, 0.0, 1024.0, 256.0),"core":"battle.floors"}));
    let lasso = json!([[-128, -128], [1152, -128], [1152, 640], [-128, 640]]);
    let fill = |avoid: Value, land: bool| json!({"lasso":lasso,"mix":[{"slot":"prop.rubble"}],"spacing":0.5,"seed":3,"avoid":avoid,"keep_on_land":land});
    let within = |s: &Session, x: [f64; 2], y: [f64; 2]| props(s).iter().filter(|p| p[0] > x[0] && p[0] < x[1] && p[1] > y[0] && p[1] < y[1]).count();
    let (room, pit) = (([64.0, 448.0], [64.0, 448.0]), ([768.0, 1024.0], [0.0, 256.0]));
    for (avoid, land, in_pit) in [(json!([]), false, true), (json!([{"core":"battle.floors"}]), false, false), (json!([]), true, false)] {
        run(&r, &mut s, "scatter.fill", fill(avoid.clone(), land));
        assert_eq!(within(&s, room.0, room.1) > 0, !land, "{avoid}: rubble stands in the room but where it is kept to open ground");
        assert_eq!(within(&s, pit.0, pit.1) > 0, in_pit, "{avoid}: and in the pit where it is not kept off");
        run(&r, &mut s, "history.undo", json!({}));
    }
}

/// A wall plan is something to keep off, not an area to fill or to keep to (R7 B5; review of #904): named it is
/// refused, and a fill kept to what its layer holds is kept to the areas there, with or without a plan.
#[test]
fn a_wall_plan_is_no_area_to_fill_or_to_keep_to() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    let plan = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::WallPlan(_))).unwrap().id().raw();
    assert!(call(&r, &mut s, "scatter.fill", json!({"object":plan,"mix":[{"slot":"prop.rubble"}]})).is_err());
    let lasso = json!([[-128, -128], [640, -128], [640, 640], [-128, 640]]);
    let fill = |bound: Value| json!({"lasso":lasso,"mix":[{"slot":"prop.rubble"}],"spacing":0.5,"seed":3,"avoid":[],"bound":bound});
    assert!(call(&r, &mut s, "scatter.fill", fill(json!([plan]))).is_err());
    let _ = call(&r, &mut s, "scatter.fill", fill(json!(["battle.walls"])));
    assert!(props(&s).is_empty(), "none is kept to the walls: {}", props(&s).len());
}

/// The number labels on the map: what each says, and where it stands, in the order they are drawn.
fn numbers(s: &Session) -> Vec<(String, [f64; 2])> {
    let map = s.map().unwrap();
    let nodes = map.layer(CoreKind::BattleNotes).into_iter().flat_map(|c| c.nodes.iter());
    nodes
        .flat_map(|n| n.objects().iter())
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Label(l) if l.style.as_str() == "rooms.number" => match l.anchor {
                fantasymapcraft_doc::LabelAnchor::Point(p) => Some((l.text.clone(), [p.x as f64 / 1024.0, p.y as f64 / 1024.0])),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// What the number in room `id` says.
fn number_in(s: &Session, id: u64) -> Option<String> {
    let seen = fantasymapcraft_tools::rooms::seen(s.map().unwrap()).unwrap();
    numbers(s).into_iter().find(|(_, at)| seen.room_at(*at) == Some(id)).map(|(text, _)| text)
}

/// `battle.number_rooms` (R7 B6): rooms are numbered in reading order, whatever order they were drawn in, a passage only
/// when asked and said when left; a room drawn later takes the next number, the others staying; `renumber` writes them
/// in order again but for one written by hand; each is one undo step, and with nothing to do it is refused.
#[test]
fn rooms_are_numbered_in_reading_order_and_keep_their_numbers() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"battle"}));
    assert!(call(&r, &mut s, "battle.number_rooms", json!({})).is_err(), "no rooms yet");
    let room = |s: &mut Session, corners: Value| run(&r, s, "battle.room", json!({"corners":corners})).value["room"].as_u64().unwrap();
    // Drawn last to first: one below, then the right of two that stand side by side (a little higher), then the left.
    let below = room(&mut s, rect(-512.0, 192.0, -128.0, 512.0));
    let right = room(&mut s, rect(128.0, -320.0, 512.0, 0.0));
    let left = room(&mut s, rect(-512.0, -256.0, -128.0, 64.0));
    let passage = room(&mut s, rect(-128.0, -192.0, 128.0, -128.0));
    let before = hash(&s);
    let done = run(&r, &mut s, "battle.number_rooms", json!({}));
    let said = |s: &Session, rooms: &[u64]| rooms.iter().map(|&id| number_in(s, id).unwrap_or_default()).collect::<Vec<_>>();
    assert_eq!(said(&s, &[left, right, below, passage]), ["1", "2", "3", ""]);
    assert_eq!(done.value["passages"], json!([passage]));
    assert!(done.notices.iter().any(|n| n.english().contains("passage")), "{:?}", done.notices);
    run(&r, &mut s, "history.undo", json!({}));
    assert_eq!(hash(&s), before);
    run(&r, &mut s, "history.redo", json!({}));
    assert!(call(&r, &mut s, "battle.number_rooms", json!({})).is_err(), "all are numbered");

    // A room above them all takes the next number; numbering again puts them in order, the one written by hand staying.
    let above = room(&mut s, rect(-512.0, -576.0, -128.0, -320.0));
    run(&r, &mut s, "battle.number_rooms", json!({"passages":true}));
    let first = said(&s, &[above, left, right, below]);
    assert_eq!((&first[1..], first[0] != number_in(&s, passage).unwrap()), (["1", "2", "3"].map(String::from).as_slice(), true));
    let of = |s: &Session, text: &str| -> u64 {
        let map = s.map().unwrap();
        map.objects().iter().find(|o| matches!(o.payload(), Payload::Label(l) if l.text == text)).unwrap().id().raw()
    };
    let by_hand = of(&s, "2");
    run(&r, &mut s, "label.edit", json!({"id":by_hand,"text":"9a"}));
    run(&r, &mut s, "battle.number_rooms", json!({"renumber":true}));
    let again = said(&s, &[above, left, right, below]);
    assert_eq!((again[0].as_str(), again[2].as_str()), ("1", "9a"));
    let n: Vec<u32> = [&again[0], &again[1], &again[3]].into_iter().map(|t| t.parse().unwrap()).collect();
    assert!(n.is_sorted(), "{again:?}");
    assert!(call(&r, &mut s, "battle.number_rooms", json!({"renumber":true})).is_err(), "in order already");

    // Two rooms joined hold two numbers: numbering again leaves one.
    run(&r, &mut s, "battle.merge", json!({"room":left,"with":passage}));
    let had = numbers(&s).len();
    run(&r, &mut s, "battle.number_rooms", json!({"renumber":true}));
    assert_eq!(numbers(&s).len(), had - 1);
    run(&r, &mut s, "layer.set_locked", json!({"core":"battle.notes","on":true}));
    let _ = room(&mut s, rect(-512.0, 576.0, -128.0, 768.0));
    assert!(call(&r, &mut s, "battle.number_rooms", json!({})).is_err(), "Notes is locked");
}

/// A room's number keeps off what stands in the room's middle, inside the room; with the room full it stands there all
/// the same.
#[test]
fn a_rooms_number_keeps_off_the_table_in_the_middle() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone");
    let middle = [256.0, 256.0];
    let off = |at: [f64; 2]| (at[0] - middle[0]).abs().max((at[1] - middle[1]).abs());
    run(&r, &mut s, "battle.number_rooms", json!({}));
    let alone = off(numbers(&s)[0].1);
    run(&r, &mut s, "history.undo", json!({}));
    run(&r, &mut s, "symbol.place", json!({"slot":"prop.table","x":middle[0],"y":middle[1]}));
    run(&r, &mut s, "battle.number_rooms", json!({}));
    let at = numbers(&s)[0].1;
    assert!(alone < 32.0 && off(at) > 32.0 && off(at) < 256.0, "{alone} {at:?}");
}

/// In a small room with a rug or a table in its middle the number stands beside it, on none of what the drawing covers: what
/// stands in the room is what it draws, not the square it is drawn in, which is as large as the room. A number moved by hand
/// stays.
#[test]
fn a_number_finds_the_free_floor_of_a_small_furnished_room() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"battle"}));
    let rooms = [(-512.0, "prop.rug"), (0.0, "prop.table"), (512.0, "prop.altar")];
    let mut drawn = Vec::new();
    for (x, slot) in rooms {
        run(&r, &mut s, "battle.room", json!({"corners":rect(x, 0.0, x + 320.0, 256.0),"material":"stone"}));
        let id = run(&r, &mut s, "symbol.place", json!({"slot":slot,"x":x + 160.0,"y":128.0})).value["ids"]["object"].as_u64().unwrap();
        // The box of what it draws.
        let b = run(&r, &mut s, "object.describe", json!({"id":id})).value["bounds"].clone();
        drawn.push(["x0", "y0", "x1", "y1"].map(|k| b[k].as_f64().unwrap()));
    }
    run(&r, &mut s, "battle.number_rooms", json!({}));
    let at = numbers(&s);
    run(&r, &mut s, "history.undo", json!({}));
    // How far its disc reaches, about a third of a cell.
    let disc = 21.0;
    for (((x, slot), [x0, y0, x1, y1]), (_, [px, py])) in rooms.into_iter().zip(drawn).zip(&at) {
        assert!(px - disc > x && px + disc < x + 320.0 && py - disc > 0.0 && py + disc < 256.0, "{slot}: outside its room, {px} {py}");
        assert!(px + disc < x0 || px - disc > x1 || py + disc < y0 || py - disc > y1, "{slot}: the number at {px} {py} is on {x0} {y0} {x1} {y1}");
    }
    run(&r, &mut s, "battle.number_rooms", json!({}));
    let label = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Label(_))).unwrap().id().raw();
    run(&r, &mut s, "label.move", json!({"id":label,"anchor":{"point":[-352, 128]}}));
    run(&r, &mut s, "battle.room", json!({"corners":rect(-512.0, 320.0, -192.0, 576.0),"material":"stone"}));
    run(&r, &mut s, "battle.number_rooms", json!({"renumber":true}));
    assert!(numbers(&s).iter().any(|(_, p)| *p == [-352.0, 128.0]), "the one moved by hand: {:?}", numbers(&s));
}

/// However many rooms a map has and however much stands in them, each number finds the free floor of its own room: what stands
/// in the rooms before it leaves nothing of its own out. These rugs together cover more than was once kept of a whole map.
#[test]
fn the_last_of_many_furnished_rooms_has_its_number_on_free_floor_too() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::new_map_look(fantasymapcraft_doc::MapKind::Battle).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    run(&r, &mut s, "map.new", json!({"kind":"battle","shape":"square","half_extent_mu":8192}));
    let (side, wide) = (2048.0, 1920.0);
    let mut rugs = Vec::new();
    for n in 0..36 {
        let (x, y) = (f64::from(n % 6) * side - 3.0 * side, f64::from(n / 6) * side - 3.0 * side);
        run(&r, &mut s, "battle.room", json!({"corners":rect(x, y, x + wide, y + wide),"material":"stone"}));
        let id = run(&r, &mut s, "symbol.place", json!({"slot":"prop.rug","x":x + wide / 2.0,"y":y + wide / 2.0,"scale":12.0})).value["ids"]["object"]
            .as_u64()
            .unwrap();
        let b = run(&r, &mut s, "object.describe", json!({"id":id})).value["bounds"].clone();
        rugs.push(["x0", "y0", "x1", "y1"].map(|k| b[k].as_f64().unwrap()));
    }
    run(&r, &mut s, "battle.number_rooms", json!({}));
    let at = numbers(&s);
    assert_eq!(at.len(), rugs.len());
    for ((n, [px, py]), [x0, y0, x1, y1]) in at.iter().zip(rugs) {
        assert!(*px < x0 || *px > x1 || *py < y0 || *py > y1, "number {n} at {px} {py} is on the rug {x0} {y0} {x1} {y1}");
    }
}

/// A room's number stands on a round disc wider than its digits, however many (N-B-09); a note has its letters' halo.
#[test]
fn a_rooms_number_stands_on_a_disc_and_a_note_does_not() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = one_room(&r, "stone").with_fonts(fantasymapcraft_tools::host_fonts());
    let size = |rings: &[Vec<[f64; 2]>]| {
        let of = |i: usize| {
            let v = rings.iter().flatten().map(|p| p[i]);
            v.clone().fold(f64::NEG_INFINITY, f64::max) - v.fold(f64::INFINITY, f64::min)
        };
        [of(0), of(1)]
    };
    let mut halos = |style: &str, text: &str| {
        run(&r, &mut s, "label.add", json!({"text":text,"style":style,"anchor":{"point":[256, 256]}}));
        let paths = paths_over(&s, s.map().unwrap().meta().extent, CoreKind::BattleNotes);
        run(&r, &mut s, "history.undo", json!({}));
        paths.into_iter().map(|(paint, rings)| (format!("{paint:?}"), size(&rings))).collect::<Vec<_>>()
    };
    let round = |[w, h]: [f64; 2]| (w - h).abs() < w * 0.02;
    let (one, many) = (halos("rooms.number", "1"), halos("rooms.number", "1284"));
    for found in [&one, &many] {
        // The disc and its ring, in two colours.
        assert!(matches!(&found[..], [(a, disc), (b, ring)] if a != b && round(*disc) && round(*ring) && disc[0] < ring[0]), "{found:?}");
    }
    assert!(many[0].1[0] > one[0].1[0], "more digits have a wider disc");
    let note = halos("rooms.note", "Trapdoor to 3");
    assert!(matches!(&note[..], [(_, halo)] if halo[0] > 2.0 * halo[1]), "{note:?}");
}

/// Review of #905: a number in a style that is the look's room-number style by another name is a room's number; and a
/// style a theme shares with World maps stands on a disc on a Battle map alone.
#[test]
fn a_number_is_known_by_its_style_under_any_name_and_only_on_a_battle_map() {
    use fantasymapcraft_pack::{Pack, PackLimits};
    let theme = include_str!("../../../../packs/battle-stone-and-timber/themes/stone-and-timber.toml")
        .replace("modes = [\"battle\"]", "modes = [\"world\", \"battle\"]\naliases = { \"custom.number\" = \"rooms.number\" }")
        .replace("halo = \"wall_cap\"", "halo = \"ink\"")
        .replace("id = \"stone-and-timber\"", "id = \"shared\"");
    let manifest = "format = 1\nid = \"shared\"\nversion = 1\nname = \"Shared\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\", \"battle\"]\n";
    let files: [(&str, &[u8]); 2] = [("pack.toml", manifest.as_bytes()), ("themes/shared.toml", theme.as_bytes())];
    let pack = Pack::load(&files, &PackLimits::default()).unwrap();
    let r = fantasymapcraft_tools::registry().unwrap();
    let drawn = |kind: fantasymapcraft_doc::MapKind, core: CoreKind| {
        let look = fantasymapcraft_tools::packs::host_look(kind).unwrap();
        let packs = fantasymapcraft_tools::packs::host_packs().unwrap().into_iter().chain([std::sync::Arc::new(pack.clone())]);
        let mut s = Session::new().with_look(look).with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
        run(&r, &mut s, "map.new", json!({"kind":kind}));
        let mut s = super::naming_no_look(&s, s.look().unwrap().clone());
        run(&r, &mut s, "label.add", json!({"text":"1","style":"custom.number","anchor":{"point":[128, 128]}}));
        let paths = paths_over(&s, s.map().unwrap().meta().extent, core).len();
        (s, paths)
    };
    let (_, world) = drawn(fantasymapcraft_doc::MapKind::World, CoreKind::WorldNames);
    let (mut s, battle) = drawn(fantasymapcraft_doc::MapKind::Battle, CoreKind::BattleNotes);
    assert_eq!((world, battle), (1, 2), "a halo there, a disc and its ring here");
    run(&r, &mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)}));
    assert!(call(&r, &mut s, "battle.number_rooms", json!({})).is_err(), "the room has its number");
    run(&r, &mut s, "battle.room", json!({"corners":rect(320.0, 0.0, 576.0, 256.0)}));
    run(&r, &mut s, "battle.number_rooms", json!({}));
    assert_eq!(numbers(&s).iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["2"]);
}
