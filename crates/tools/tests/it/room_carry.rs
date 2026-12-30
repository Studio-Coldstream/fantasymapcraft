//! `battle.move_rooms`, `battle.copy_rooms` and `battle.resize_room` (D334): what stands in a room goes with it, in one undo step.
//! What becomes of walls and doors is `battle`'s own test (`battle/it::carry`).

use super::*;
use crate::rooms::{plan, rect};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{LabelAnchor, MapKind, Payload};
use fantasymapcraft_tools::packs::{host_look, host_packs};

fn battle_map() -> Session {
    let mut s = Session::new().with_look(host_look(MapKind::Battle).unwrap()).with_packs(host_packs().unwrap()).with_fonts(fantasymapcraft_tools::host_fonts());
    run(&mut s, "map.new", json!({"kind":"battle","seed":4}));
    s
}

fn run(s: &mut Session, tool: &str, p: Value) -> Outcome {
    call(&fantasymapcraft_tools::registry().unwrap(), s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {e:?}"))
}

/// The points of object `id`: a symbol's or a label's place, an area's corners.
fn at(s: &Session, id: u64) -> Vec<[f64; 2]> {
    let mu = |p: fantasymapcraft_geom::GridPoint| [p.to_mu().0.0, p.to_mu().1.0];
    match s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().payload() {
        Payload::Instance { xform, .. } => vec![mu(xform.point())],
        Payload::Label(l) => match &l.anchor {
            LabelAnchor::Point(p) => vec![mu(*p)],
            LabelAnchor::Curve(c) => c.iter().map(|p| mu(*p)).collect(),
        },
        Payload::Surface(a) => a.area.rings().flat_map(|r| r.points().to_vec()).map(mu).collect(),
        Payload::FillArea(f) => f.shape.rings().flat_map(|r| r.points().to_vec()).map(mu).collect(),
        other => panic!("{:?}", other.kind()),
    }
}

/// Two rooms with a door between them, and in the first a table, a pool, a note, its number and a fill; a barrel in the second.
struct Hall {
    s: Session,
    rooms: [u64; 2],
    inside: Vec<u64>,
    barrel: u64,
}

fn hall() -> Hall {
    let mut s = battle_map();
    let object = |o: Outcome| o.value["ids"]["object"].as_u64().unwrap();
    let rooms =
        [(0.0, 512.0), (512.0, 768.0)].map(|(x0, x1)| run(&mut s, "battle.room", json!({"corners":rect(x0, 0.0, x1, 512.0)})).value["room"].as_u64().unwrap());
    let shared = plan(&s).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    run(&mut s, "battle.opening", json!({"wall":shared,"at":64}));
    let mut inside = vec![
        object(run(&mut s, "symbol.place", json!({"slot":"prop.barrel","x":100,"y":100}))),
        object(run(&mut s, "surface.draw", json!({"kind":"water","outline":rect(128.0, 256.0, 256.0, 384.0),"core":"battle.floors"}))),
        object(run(&mut s, "label.add", json!({"text":"Damp","style":"rooms.note","anchor":{"point":[200, 60]}}))),
        object(run(&mut s, "scatter.fill", json!({"polygon":[rect(300.0, 300.0, 460.0, 460.0)],"mix":[{"slot":"prop.crate"}],"seed":3}))),
    ];
    run(&mut s, "battle.number_rooms", json!({}));
    let map = s.map().unwrap();
    let number = |text: &str| map.objects().iter().find(|o| matches!(o.payload(), Payload::Label(l) if l.text == text)).unwrap().id().raw();
    inside.push(number("1"));
    // In a layer that came with it.
    inside.push(object(run(&mut s, "symbol.place", json!({"slot":"prop.rubble","core":"battle.trees","x":60,"y":440,"seed":1}))));
    let barrel = object(run(&mut s, "symbol.place", json!({"slot":"prop.barrel","x":600,"y":100})));
    Hall { s, rooms, inside, barrel }
}

#[test]
fn what_stands_in_a_room_moves_with_it_in_one_step() {
    let Hall { mut s, rooms, inside, barrel } = hall();
    let before: Vec<_> = inside.iter().map(|&id| at(&s, id)).collect();
    // A symbol is placed on the grid.
    let stands = at(&s, barrel);
    let (steps, hash_before) = (s.history().undo_steps().count(), hash(&s));
    let out = run(&mut s, "battle.move_rooms", json!({"rooms":[rooms[0]],"offset":[-640, 65]}));
    assert!(out.notices.iter().any(|n| n.english().contains("is two now")), "{:?}", out.notices);
    // To the nearest sixteenth of a cell, all alike.
    let by: [f64; 2] = serde_json::from_value(out.value["offset"].clone()).unwrap();
    assert_eq!(by[0], -640.0);
    for (&id, was) in inside.iter().zip(&before) {
        let to: Vec<_> = was.iter().map(|p| [p[0] + by[0], p[1] + by[1]]).collect();
        assert_eq!(at(&s, id), to, "object {id}");
    }
    assert_eq!(at(&s, barrel), stands, "the other room's stays");
    assert_eq!(plan(&s).unwrap().openings.len(), 2, "each room keeps the door they shared");
    assert_eq!(s.history().undo_steps().count(), steps + 1);
    run(&mut s, "history.undo", json!({}));
    assert_eq!(hash(&s), hash_before);

    // Left behind when asked, and what is locked stays, said.
    run(&mut s, "battle.move_rooms", json!({"rooms":[rooms[0]],"offset":[-640, 0],"contents":false}));
    assert_eq!(inside.iter().map(|&id| at(&s, id)).collect::<Vec<_>>(), before);
    run(&mut s, "history.undo", json!({}));
    run(&mut s, "object.set_locked", json!({"ids":[inside[0]],"locked":true}));
    let out = run(&mut s, "battle.move_rooms", json!({"rooms":[rooms[0]],"offset":[-640, 0],"with":[barrel]}));
    assert!(out.notices.iter().any(|n| n.english().contains("1 locked thing")), "{:?}", out.notices);
    assert_eq!((at(&s, inside[0]), at(&s, barrel)), (before[0].clone(), vec![[stands[0][0] - 640.0, stands[0][1]]]));
}

/// A copy has all the first has but its number, stands beside it where there is room, on the page, and is a room by itself.
#[test]
fn a_room_is_copied_beside_itself_with_what_stands_in_it() {
    let Hall { mut s, rooms, inside, .. } = hall();
    let before = plan(&s).unwrap();
    let steps = s.history().undo_steps().count();
    let out = run(&mut s, "battle.copy_rooms", json!({"rooms":[rooms[0]]}));
    assert_eq!(s.history().undo_steps().count(), steps + 1);
    let after = plan(&s).unwrap();
    assert_eq!((after.rooms.len(), after.openings.len()), (3, 2));
    assert!(before.walls.iter().all(|w| after.walls.contains(w)), "the first is as it was");
    let by: [f64; 2] = serde_json::from_value(out.value["offset"].clone()).unwrap();
    assert!(by.iter().any(|v| v.abs() >= 512.0), "beside it: {by:?}");
    let copies: Vec<u64> = serde_json::from_value(out.value["copies"].clone()).unwrap();
    let map = s.map().unwrap();
    let crates = |fill: u64| map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { area: Some((f, _)), .. } if f.raw() == fill)).count();
    assert_eq!(copies.len(), 4 + crates(inside[3]), "the barrel, the pool, the note, the rubble and the fill's crates");
    let places: Vec<_> = copies.iter().flat_map(|&id| at(&s, id)).collect();
    for p in inside[..3].iter().flat_map(|&id| at(&s, id)) {
        assert!(places.contains(&[p[0] + by[0], p[1] + by[1]]), "{p:?} in {places:?}");
    }
    assert!(
        !copies.iter().any(|&id| matches!(s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().payload(), Payload::Label(l) if l.text == "1"))
    );
    let r = fantasymapcraft_tools::registry().unwrap();
    assert!(call(&r, &mut s, "battle.copy_rooms", json!({"rooms":[rooms[0]],"offset":[64, 0]})).is_err(), "not onto itself");
}

#[test]
fn a_room_is_resized_and_several_are_changed_and_deleted_at_once() {
    let Hall { mut s, rooms, inside, .. } = hall();
    let barrel = at(&s, inside[0]);
    run(&mut s, "battle.resize_room", json!({"room":rooms[0],"box":[[-128, 0], [512, 640]]}));
    let seen = fantasymapcraft_tools::rooms::seen(s.map().unwrap()).unwrap();
    assert!(seen.room_at([-100.0, 600.0]) == Some(rooms[0]) && seen.room_at([600.0, 600.0]).is_none());
    assert_eq!(at(&s, inside[0]), barrel);
    let r = fantasymapcraft_tools::registry().unwrap();
    for bad in
        [json!({"room":rooms[0],"box":[[0, 0], [600, 512]]}), json!({"room":rooms[0],"box":[[0, 0], [0, 512]]}), json!({"room":99,"box":[[0, 0], [64, 64]]})]
    {
        let was = hash(&s);
        assert!(call(&r, &mut s, "battle.resize_room", bad.clone()).is_err(), "{bad}");
        assert_eq!(hash(&s), was);
    }
    run(&mut s, "battle.restyle", json!({"rooms":rooms,"floor":"planks","material":"timber"}));
    let p = plan(&s).unwrap();
    assert!(
        p.rooms.iter().all(|r| r.floor == fantasymapcraft_doc::FloorKind::Planks)
            && p.walls.iter().all(|w| w.material == fantasymapcraft_doc::WallMaterial::Timber)
    );
    run(&mut s, "battle.delete", json!({"rooms":rooms}));
    assert!(plan(&s).unwrap().walls.is_empty());
}

/// A fill that reaches out of the room stays, though its middle is inside; one drawn all round the room's inside goes.
#[test]
fn a_fill_goes_with_a_room_only_when_all_of_it_is_inside() {
    let mut s = battle_map();
    let room = run(&mut s, "battle.room", json!({"corners":rect(-384.0, -384.0, 0.0, 0.0)})).value["room"].as_u64().unwrap();
    let fill = |s: &mut Session, r: Value| {
        run(s, "scatter.fill", json!({"polygon":[r],"mix":[{"slot":"prop.crate"}],"seed":3})).value["ids"]["object"].as_u64().unwrap()
    };
    let inside = fill(&mut s, rect(-384.0, -384.0, 0.0, 0.0));
    let across = fill(&mut s, rect(-330.0, -330.0, 40.0, -40.0));
    let before = (at(&s, inside), at(&s, across));
    run(&mut s, "battle.move_rooms", json!({"rooms":[room],"offset":[-256, 0]}));
    assert_ne!(at(&s, inside), before.0);
    assert_eq!(at(&s, across), before.1);
}

/// What gives way to a room moved over it stands where it stood once the room is away again.
#[test]
fn a_fill_a_room_was_moved_over_comes_back() {
    let mut s = battle_map();
    let room = run(&mut s, "battle.room", json!({"corners":rect(-640.0, -128.0, -384.0, 128.0)})).value["room"].as_u64().unwrap();
    let fill = json!({"polygon":[rect(-128.0, -256.0, 512.0, 256.0)],"mix":[{"slot":"prop.barrel"}],"density":1.0,"seed":3});
    run(&mut s, "scatter.fill", fill);
    let stand = |s: &Session| {
        let of_fill = |o: &std::sync::Arc<fantasymapcraft_doc::Object>| match o.payload() {
            Payload::Instance { area: Some(_), xform, placement, choice } if !placement.tombstone => Some(format!("{xform:?} {choice:?}")),
            _ => None,
        };
        s.map().unwrap().objects().iter().filter_map(of_fill).collect::<std::collections::BTreeSet<_>>()
    };
    let before = stand(&s);
    run(&mut s, "battle.move_rooms", json!({"rooms":[room],"offset":[640, 0]}));
    let under = stand(&s);
    assert!(under.len() < before.len(), "{} of {}", under.len(), before.len());
    run(&mut s, "battle.move_rooms", json!({"rooms":[room],"offset":[-640, 0]}));
    assert_eq!(stand(&s), before);
}

/// A copy goes near by where it lies on nothing: not on what stands to the right of the room, nor on a cave's rock, and in the cave the
/// room is in; where a person sees it, if there is such a place. Where there is none near, only other rooms are kept off.
#[test]
fn a_copy_goes_where_it_lies_on_nothing() {
    let mut s = battle_map();
    run(&mut s, "battle.cave", json!({"outline":rect(-800.0, -300.0, 800.0, 300.0),"rough":0.0,"seed":2}));
    let room = run(&mut s, "battle.room", json!({"corners":rect(-128.0, -128.0, 128.0, 128.0)})).value["room"].as_u64().unwrap();
    for y in [-64.0, 64.0] {
        run(&mut s, "symbol.place", json!({"slot":"prop.barrel","x":320.0,"y":y}));
    }
    let copy = |s: &mut Session, more: Value| {
        let mut p = json!({"rooms":[room]});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<[f64; 2]>(run(s, "battle.copy_rooms", p).value["offset"].clone()).unwrap()
    };
    let by = copy(&mut s, json!({}));
    assert!(by[0] <= -320.0 && by[1].abs() <= 128.0, "to the left, in the cave and off the barrels: {by:?}");
    run(&mut s, "history.undo", json!({}));
    let by = copy(&mut s, json!({"seen":[[-200, -300], [800, 300]]}));
    assert!(by[0] >= 448.0, "past the barrels, where it is seen: {by:?}");
    run(&mut s, "history.undo", json!({}));

    // Barrels all round: beside it all the same, on no room.
    for (x, y) in (-11..12).flat_map(|x| (-9..10).map(move |y| (f64::from(x), f64::from(y)))) {
        if x.abs() > 3.0 || y.abs() > 3.0 {
            run(&mut s, "symbol.place", json!({"slot":"prop.barrel","x":64.0 * x,"y":64.0 * y}));
        }
    }
    let by = copy(&mut s, json!({}));
    assert!(by.iter().any(|v| v.abs() >= 256.0), "on no room: {by:?}");
}

/// A symbol of a fill that is locked stays where it is when its room is moved, and is not copied; the rest goes, and it is said.
#[test]
fn a_locked_symbol_of_a_fill_stays_and_the_rest_goes() {
    let mut s = battle_map();
    let room = run(&mut s, "battle.room", json!({"corners":rect(-384.0, -384.0, 0.0, 0.0)})).value["room"].as_u64().unwrap();
    run(&mut s, "scatter.fill", json!({"polygon":[rect(-350.0, -350.0, -30.0, -30.0)],"mix":[{"slot":"prop.crate"}],"seed":3}));
    let of_fill = |s: &Session| -> Vec<u64> {
        let live = |o: &&std::sync::Arc<fantasymapcraft_doc::Object>| matches!(o.payload(), Payload::Instance { area: Some(_), placement, .. } if !placement.tombstone);
        s.map().unwrap().objects().iter().filter(live).map(|o| o.id().raw()).collect()
    };
    let all = of_fill(&s);
    assert!(all.len() > 1);
    run(&mut s, "object.set_locked", json!({"ids":[all[0]],"locked":true}));
    let before: Vec<_> = all.iter().map(|&id| at(&s, id)[0]).collect();
    let told = |o: &Outcome| o.notices.iter().any(|n| n.english().contains("1 locked thing"));
    let copied = run(&mut s, "battle.copy_rooms", json!({"rooms":[room],"offset":[448, 0]}));
    assert!(told(&copied) && copied.value["copies"].as_array().unwrap().len() == all.len() - 1, "{:?}", copied.notices);
    run(&mut s, "history.undo", json!({}));
    let moved = run(&mut s, "battle.move_rooms", json!({"rooms":[room],"offset":[-448, 0]}));
    assert!(told(&moved), "{:?}", moved.notices);
    assert_eq!(at(&s, all[0])[0], before[0]);
    let gone = |x: f64| of_fill(&s).iter().filter(|&&id| (at(&s, id)[0][0] < -400.0) == (x < 0.0)).count();
    assert_eq!((gone(-1.0) > 0, gone(1.0)), (true, 1), "all but the locked one went with the room");
}

/// What was taken is pasted as it was, whatever became of the room since, here or on another map; not over another room, and not on
/// cells of another size.
#[test]
fn rooms_are_pasted_as_they_were_when_they_were_taken() {
    let Hall { mut s, rooms, inside, .. } = hall();
    let kept = run(&mut s, "battle.take_rooms", json!({"rooms":[rooms[0]]})).value["kept"].clone();
    let size = |s: &Session, room: u64| {
        let [a, b] = fantasymapcraft_tools::rooms::seen(s.map().unwrap()).unwrap().room_box(room).unwrap();
        [b[0] - a[0], b[1] - a[1]]
    };
    let was = size(&s, rooms[0]);
    // Changed, then another drawn under its number: neither is what is pasted.
    run(&mut s, "battle.resize_room", json!({"room":rooms[0],"box":[[256, 0], [512, 128]]}));
    run(&mut s, "object.delete", json!({"ids":[inside[0]]}));
    let steps = s.history().undo_steps().count();
    let out = run(&mut s, "battle.paste_rooms", json!({"kept":kept}));
    assert_eq!(s.history().undo_steps().count(), steps + 1);
    let pasted = out.value["rooms"][0].as_u64().unwrap();
    assert!(size(&s, pasted) == was && size(&s, rooms[0]) != was);
    let barrels = |s: &Session, ids: &Value| {
        let ids = ids.as_array().unwrap().iter().map(|v| v.as_u64().unwrap());
        ids.filter(|&id| matches!(s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().payload(), Payload::Instance { .. })).count()
    };
    assert!(barrels(&s, &out.value["pasted"]) > 1, "the barrel and the crates");

    let mut other = battle_map();
    let out = run(&mut other, "battle.paste_rooms", json!({"kept":kept,"seen":[[-900, -600], [900, 600]]}));
    let there = out.value["rooms"][0].as_u64().unwrap();
    assert_eq!((size(&other, there), plan(&other).unwrap().openings.len()), (was, 1));
    let r = fantasymapcraft_tools::registry().unwrap();
    assert!(call(&r, &mut other, "battle.paste_rooms", json!({"kept":kept,"offset":out.value["offset"]})).is_err(), "not over another room");
    let mut bad = kept.clone();
    bad["plan"]["cell_log2"] = json!(kept["plan"]["cell_log2"].as_u64().unwrap() + 1);
    assert!(call(&r, &mut battle_map(), "battle.paste_rooms", json!({"kept":bad})).is_err());
}

/// The canvas shows of rooms being moved what the move does: a wall that stands on its own in them goes along, and no other.
#[test]
fn a_wall_that_stands_in_a_room_is_lifted_with_it() {
    let Hall { mut s, rooms, .. } = hall();
    for x in [200, 640] {
        run(&mut s, "battle.wall", json!({"steps":[[x, 160], [x, 224]]}));
    }
    let free = |p: &fantasymapcraft_doc::WallPlan| p.walls.iter().filter(|w| w.free).map(|w| (w.id, w.a)).collect::<Vec<_>>();
    let of = |map: &fantasymapcraft_doc::Map| free(fantasymapcraft_tools::rooms::plan_of(map).unwrap());
    let all = free(&plan(&s).unwrap());
    let lifted = fantasymapcraft_tools::room_carry::lifted(s.map().unwrap(), &[rooms[0]], true).unwrap();
    let bare = fantasymapcraft_tools::room_carry::lifted(s.map().unwrap(), &[rooms[0]], false).unwrap();
    assert_eq!((of(&lifted.rooms), of(&lifted.ground_map)), (vec![all[0]], vec![all[1]]));
    assert_eq!((of(&bare.rooms), of(&bare.ground_map)), (vec![], all.clone()), "nothing goes along");
    run(&mut s, "battle.move_rooms", json!({"rooms":[rooms[0]],"offset":[-640, 0]}));
    let now = free(&plan(&s).unwrap());
    assert!(now.contains(&all[1]) && !now.contains(&all[0]), "{now:?}");
}
