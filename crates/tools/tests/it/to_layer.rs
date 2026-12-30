//! `object.to_layer`: what goes into another layer, what stays, and that it is one step of any number of things.

use super::*;
use crate::battle::{battle, set_pack};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{CoreKind, Map};

fn run(s: &mut Session, command: &str, params: Value) -> Result<Value, String> {
    call(&fantasymapcraft_tools::registry().unwrap(), s, command, params)
        .map(|o| o.value)
        .map_err(|e| fantasymapcraft_base::Explain::message(&e.error).english())
}

fn made(s: &mut Session, command: &str, params: Value) -> u64 {
    run(s, command, params).unwrap()["ids"]["object"].as_u64().unwrap()
}

fn crate_at(s: &mut Session, x: f64) -> u64 {
    made(s, "symbol.place", json!({ "slot": "prop.crate", "x": x, "y": 0 }))
}

fn add(s: &mut Session, core: &str) -> u64 {
    run(s, "layer.add", json!({ "core": core, "name": "Ambushers" })).unwrap()["ids"]["layer"].as_u64().unwrap()
}

/// The core layer and the layer that hold `id`.
fn home(map: &Map, id: u64) -> (CoreKind, u64) {
    let id = ObjectId::from_raw(id).unwrap();
    let holds = |c: &fantasymapcraft_doc::CoreLayer| c.nodes.iter().find(|n| n.objects().contains(&id)).map(|n| (c.kind, n.id.0.raw()));
    map.layers().iter().find_map(holds).unwrap()
}

/// Symbols go into any layer that keeps them, in the order they are drawn in and unchanged; one undo puts all of them back, and the map is
/// then as it was. A core layer the map does not have comes with them, and so does a new layer.
#[test]
fn symbols_go_into_another_layer_and_one_undo_puts_them_back() {
    let mut s = battle(vec![set_pack()], 1024);
    let [a, b, c] = [0.0, 100.0, 200.0].map(|x| crate_at(&mut s, x));
    let own = add(&mut s, "battle.props");
    let before = s.map().unwrap().clone();
    let first = s.history().undo_steps().count();
    // Named out of order, and one twice over in both layers.
    let out = run(&mut s, "object.to_layer", json!({ "ids": [c, a], "layer": own })).unwrap();
    assert_eq!((&out["moved"], &out["ids"]["layer"]), (&json!([a, c]), &json!(own)));
    let map = s.map().unwrap();
    assert_eq!([a, b, c].map(|id| home(map, id).1 == own), [true, false, true]);
    let id = ObjectId::from_raw(a).unwrap();
    assert_eq!(map.object(id).unwrap().content(), before.object(id).unwrap().content());
    let same = run(&mut s, "object.to_layer", json!({ "ids": [a], "layer": own })).unwrap();
    assert_eq!(same["moved"], json!([]), "there already");

    let steps = s.history().undo_steps().count();
    assert!(s.map().unwrap().layer(CoreKind::BattleTrees).is_none());
    let out = run(&mut s, "object.to_layer", json!({ "ids": [a, b, c], "core": "battle.trees", "new": "Hidden" })).unwrap();
    let map = s.map().unwrap();
    assert!([a, b, c].iter().all(|id| home(map, *id) == (CoreKind::BattleTrees, out["ids"]["layer"].as_u64().unwrap())));
    assert_eq!(s.history().undo_steps().count(), steps + 1);
    run(&mut s, "history.undo", json!({})).unwrap();
    assert!(s.map().unwrap().layer(CoreKind::BattleTrees).is_none());
    run(&mut s, "history.redo", json!({})).unwrap();
    assert_eq!(home(s.map().unwrap(), b).0, CoreKind::BattleTrees);
    while s.history().undo_steps().count() > first {
        run(&mut s, "history.undo", json!({})).unwrap();
    }
    assert_eq!(s.map().unwrap().semantic_hash(), before.semantic_hash());
}

/// Rooms' walls, painted ground of another tab, what is locked and what goes into a locked layer: refused by name, and nothing at all moves.
#[test]
fn what_stays_refuses_them_all() {
    let mut s = battle(vec![set_pack()], 1024);
    let loose = crate_at(&mut s, 0.0);
    let own = add(&mut s, "battle.props");
    run(&mut s, "battle.room", json!({ "corners": [[256, 256], [512, 256], [512, 512], [256, 512]] })).unwrap();
    let map = s.map().unwrap();
    let plan = map.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::WallPlan(_))).unwrap().id().raw();
    let area = json!({ "kind": "bog", "outline": [[-300, -300], [-200, -300], [-200, -200]] });
    let bog = made(&mut s, "surface.draw", area);
    let held = crate_at(&mut s, 50.0);
    run(&mut s, "object.set_locked", json!({ "ids": [held], "locked": true })).unwrap();
    let before = s.map().unwrap().semantic_hash();
    for (id, why) in [(plan, "stays in its layer"), (bog, "only symbols go"), (held, "is locked")] {
        let refused = run(&mut s, "object.to_layer", json!({ "ids": [loose, id], "layer": own })).unwrap_err();
        assert!(refused.contains(why) && refused.contains(&id.to_string()), "{refused}");
    }
    for bad in [json!({ "ids": [loose] }), json!({ "ids": [loose], "layer": own, "core": "battle.props" }), json!({ "ids": [loose], "core": "world.places" })] {
        assert!(run(&mut s, "object.to_layer", bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(s.map().unwrap().semantic_hash(), before);
    run(&mut s, "layer.set_locked", json!({ "layer": own, "on": true })).unwrap();
    assert!(run(&mut s, "object.to_layer", json!({ "ids": [loose], "layer": own })).is_err());
}

/// Deep water and the water it lies in go together, whichever is named.
#[test]
fn deep_water_goes_with_the_water_it_lies_in() {
    let mut s = battle(vec![set_pack()], 1024);
    let paint = |s: &mut Session, kind: &str, y: f64| {
        let samples = json!([{ "t_ms": 0.0, "x": 0, "y": y }, { "t_ms": 100.0, "x": 200, "y": y }]);
        let params = json!({ "kind": kind, "radius": if kind == "water" { 40 } else { 15 }, "device": "synthetic", "default_scale": 1.0, "samples": samples });
        run(s, "surface.paint", params).unwrap();
    };
    paint(&mut s, "water", 0.0);
    paint(&mut s, "deep_water", 0.0);
    let waters: Vec<u64> = s.map().unwrap().layer(CoreKind::BattleWater).unwrap().nodes.iter().flat_map(|n| n.objects()).map(|o| o.raw()).collect();
    assert_eq!(waters.len(), 2);
    let own = add(&mut s, "battle.water");
    let deep = |s: &Session, id: u64| {
        let map = s.map().unwrap();
        matches!(map.object(ObjectId::from_raw(id).unwrap()).unwrap().payload(), fantasymapcraft_doc::Payload::Surface(w) if w.kind == fantasymapcraft_doc::SurfaceKind::DeepWater)
    };
    let one = *waters.iter().find(|id| deep(&s, **id)).unwrap();
    let out = run(&mut s, "object.to_layer", json!({ "ids": [one], "layer": own })).unwrap();
    assert_eq!(out["moved"].as_array().unwrap().len(), 2);
    let map = s.map().unwrap();
    assert!(waters.iter().all(|id| home(map, *id).1 == own));
}

/// History calls what a command of several uses did by that.
#[test]
fn an_undo_names_what_was_painted() {
    let mut s = battle(vec![set_pack()], 1024);
    let mut names = Vec::new();
    for (kind, core) in [(Some("rock"), None), (Some("deep_water"), None), (Some("bog"), None), (None, Some("battle.water")), (None, Some("battle.terrain"))] {
        let samples = json!([{ "t_ms": 0.0, "x": 0, "y": 0 }, { "t_ms": 100.0, "x": 200, "y": 0 }]);
        let mut params = json!({ "radius": 20, "device": "synthetic", "default_scale": 1.0, "samples": samples });
        for (field, value) in [("kind", kind), ("core", core)] {
            if let Some(value) = value {
                params[field] = json!(value);
            }
        }
        if kind.is_none() {
            // Something of the kind to take away: what the strokes before left is cut by one another.
            let mut first = params.clone();
            first["kind"] = json!(if core == Some("battle.water") { "water" } else { "rock" });
            first.as_object_mut().unwrap().remove("core");
            run(&mut s, "surface.paint", first).unwrap();
            params["erase"] = json!(true);
        }
        run(&mut s, "surface.paint", params).unwrap();
        names.push(s.history().undo_steps().last().unwrap().name);
    }
    let distinct: std::collections::BTreeSet<_> = names.iter().collect();
    assert_eq!(distinct.len(), names.len(), "{names:?}");
    assert!(names[0].contains("cliff") && names[1].contains("water") && names[2].contains("ground") && names[3].contains("Erase"), "{names:?}");
    run(&mut s, "surface.draw", json!({ "kind": "water", "outline": [[-300, -300], [-200, -300], [-200, -200]] })).unwrap();
    assert!(s.history().undo_steps().last().unwrap().name.contains("pool"));
}
