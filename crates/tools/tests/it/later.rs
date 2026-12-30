//! Core layers that come into a map with the edit that first needs them (D338; docs/map-format.md 4.5): Terrain and Trees on Battle maps.

use std::sync::Arc;

use fantasymapcraft_doc::{CoreKind, MapKind, SemanticHash};
use fantasymapcraft_engine::{Admission, Authority, Call, Caller, Session};

use super::*;

/// A session with no map yet.
fn empty() -> Session {
    let look = fantasymapcraft_tools::packs::new_map_look(MapKind::Battle).unwrap();
    Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
}

fn session() -> Session {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = empty();
    call(&r, &mut s, "map.new", json!({"kind":"battle"})).unwrap();
    call(&r, &mut s, "battle.room", json!({"corners":crate::rooms::rect(0.0, 0.0, 512.0, 512.0)})).unwrap();
    s
}

fn state(s: &Session) -> (SemanticHash, Vec<&'static str>) {
    let map = s.map().unwrap();
    (map.semantic_hash(), map.layers().iter().map(|l| l.kind.id()).collect())
}

fn has(s: &Session, core: &str) -> bool {
    state(s).1.contains(&core)
}

/// Whatever first needs it brings the layer, in its one step, whose undo takes it away and leaves the map as it was, to the hash; redone it is
/// what it was then. What says nothing of it brings none: showing what is shown, keeping off what is empty, a preview.
#[test]
fn a_layer_comes_with_what_first_needs_it_and_goes_with_its_undo() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut from = session();
    call(&r, &mut from, "symbol.place", json!({"slot":"prop.rubble","core":"battle.trees","x":700,"y":100,"seed":1})).unwrap();
    let id = from.map().unwrap().objects().iter().map(|o| o.id().raw()).max().unwrap();
    let copied = call(&r, &mut from, "object.copy", json!({"ids":[id]})).unwrap().value;
    let area = json!([[[600, 0], [1000, 0], [1000, 400], [600, 400]]]);
    let fill = json!({"polygon":area,"mix":[{"slot":"prop.rubble"}],"spacing":0.5,"core":"battle.trees","seed":3});
    let samples = json!([{"t_ms":0,"x":600,"y":0},{"t_ms":100,"x":800,"y":200},{"t_ms":200,"x":1000,"y":100}]);
    let spray = json!({"samples":samples,"device":"synthetic","mix":[{"slot":"prop.rubble"}],"spacing":0.5,"core":"battle.trees","seed":3});
    let needs = [
        ("symbol.place", json!({"slot":"prop.rubble","core":"battle.trees","x":700,"y":100,"seed":1,"more":[{"x":800,"y":100}]})),
        ("scatter.fill", fill.clone()),
        ("scatter.spray", spray.clone()),
        ("object.paste", json!({"arrangement":copied["arrangement"],"at":[700,100]})),
        ("layer.add", json!({"core":"battle.trees","name":"Wood"})),
        ("layer.set_visible", json!({"core":"battle.trees","on":false})),
        ("layer.set_locked", json!({"core":"battle.trees","on":true})),
    ];
    for (tool, params) in needs {
        let mut s = session();
        let (before, steps) = (state(&s), s.history().undo_steps().count());
        call(&r, &mut s, tool, params).unwrap_or_else(|e| panic!("{tool}: {:?}", e.error));
        let after = state(&s);
        assert!(has(&s, "battle.trees") && !has(&s, "battle.terrain"), "{tool}: {:?}", after.1);
        assert_eq!(s.history().undo_steps().count(), steps + 1, "{tool}: one step");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(state(&s), before, "{tool}: undone");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(state(&s), after, "{tool}: redone");
    }
    let mut s = session();
    // A layer of another size, which a preview's stamp counts by its id, and ids passed that nothing has: the layer gets another than a
    // preview can know.
    let props = s.map().unwrap().layer(CoreKind::BattleProps).unwrap().insert_into.0.raw();
    call(&r, &mut s, "layer.set_size_multiplier", json!({"layer":props,"multiplier":1.5})).unwrap();
    call(&r, &mut s, "symbol.place", json!({"slot":"prop.rubble","x":700,"y":100,"seed":1})).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    let before = state(&s);
    call(&r, &mut s, "layer.set_visible", json!({"core":"battle.trees","on":true})).unwrap();
    call(&r, &mut s, "layer.set_locked", json!({"core":"battle.trees","on":false})).unwrap();
    for (kind, params) in [("fill", fill), ("spray", spray)] {
        let shown = call(&r, &mut s, "scatter.preview", json!({ kind: params.clone() })).unwrap().value;
        assert_eq!(state(&s), before, "a preview changes nothing");
        // What is kept is what was shown.
        let mut kept = params;
        kept["stamp"] = shown["stamp"].clone();
        call(&r, &mut s, &format!("scatter.{kind}"), kept).unwrap();
        let map = s.map().unwrap();
        let trees = map.layer(CoreKind::BattleTrees).unwrap().nodes.iter().flat_map(|n| n.objects());
        let placed = trees.filter(|&&id| matches!(map.object(id).unwrap().payload(), fantasymapcraft_doc::Payload::Instance { .. })).count();
        assert_eq!(json!(placed), shown["placed"], "{kind}");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(state(&s), before);
    }
    call(&r, &mut s, "scatter.fill", json!({"polygon":area,"mix":[{"slot":"prop.rubble"}],"spacing":0.5,"avoid":[{"core":"battle.trees"}],"seed":3})).unwrap();
    assert_eq!(state(&s).1, before.1, "an empty layer is kept off without being there");
    assert!(call(&r, &mut s, "symbol.place", json!({"slot":"prop.rubble","core":"world.terrain","x":700,"y":100})).is_err());
}

/// Trees are drawn over walls and props and beneath the notes, Terrain over the ground and beneath the floors.
#[test]
fn terrain_lies_beneath_the_floors_and_trees_over_the_props() {
    use fantasymapcraft_derive::Item;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    for core in ["battle.trees", "battle.props", "battle.terrain"] {
        call(&r, &mut s, "symbol.place", json!({"slot":"prop.rubble","core":core,"x":100,"y":100,"seed":1})).unwrap();
    }
    let built = crate::look::drawn(&s);
    let at = |core| built.list.items().iter().position(|i| matches!(i, Item::Group { layer, .. } if *layer == core)).unwrap();
    let order = [CoreKind::BattleTerrain, CoreKind::BattleFloors, CoreKind::BattleWalls, CoreKind::BattleProps, CoreKind::BattleTrees];
    assert!(order.windows(2).all(|w| at(w[0]) < at(w[1])), "{:?}", order.map(at));
}

/// Two edits at once: the second finds the layer the first brings, and brings it itself when the first is withdrawn.
#[test]
fn an_edit_brings_the_layer_when_the_one_before_it_is_withdrawn() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for withdrawn in [false, true] {
        let mut s = session();
        let (authority, go) = (Authority::without_files(Caller::Ui), CancelToken::new());
        let with = Call { invocation: None, authority: &authority, cancel: &go, progress: &NoProgress };
        let admit = |s: &mut Session, x: i32| match r
            .admit(s, "symbol.place", json!({"slot":"prop.rubble","core":"battle.trees","x":x,"y":100,"seed":1}), &with)
            .unwrap()
        {
            Admission::Pending { admitted, .. } => admitted.tx,
            Admission::Done(o) => panic!("not pending: {:?}", o.value),
        };
        let (first, _) = (admit(&mut s, 700), admit(&mut s, 800));
        if withdrawn {
            s.withdraw(first).unwrap();
        }
        s.settle();
        let map = s.map().unwrap();
        let trees = map.layer(CoreKind::BattleTrees).unwrap();
        assert_eq!(trees.nodes.iter().map(|n| n.objects().len()).sum::<usize>(), if withdrawn { 1 } else { 2 });
        assert_eq!(map.layers().iter().filter(|l| l.kind == CoreKind::BattleTrees).count(), 1);
    }
}

/// The recovery journal, which begins with the making of the map, gives the same map again, layer and ids too; and the edit after it goes on.
#[test]
fn a_layer_an_edit_brought_is_recovered_from_the_journal() {
    use fantasymapcraft_testkit::memfs::MemFs;
    let r = fantasymapcraft_tools::registry().unwrap();
    let fs = Arc::new(MemFs::new());
    let mut s = empty();
    s.attach(crate::durability::owned(&fs), crate::durability::options()).unwrap();
    call(&r, &mut s, "map.new", json!({"kind":"battle"})).unwrap();
    call(&r, &mut s, "layer.set_visible", json!({"core":"battle.terrain","on":false})).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    let place = json!({"slot":"prop.rubble","core":"battle.trees","x":700,"y":100,"seed":1});
    call(&r, &mut s, "symbol.place", place.clone()).unwrap();
    let want = state(&s);
    assert!(want.1.contains(&"battle.trees") && !want.1.contains(&"battle.terrain"));
    let packs: Vec<_> = s.packs().iter().map(|p| p.as_ref().clone()).collect();
    drop(s);
    fs.reboot();
    let (s, _) = Session::recover(crate::durability::owned(&fs), None, crate::durability::options()).unwrap();
    assert_eq!(state(&s), want);
    let mut s = s.with_packs(packs);
    call(&r, &mut s, "symbol.place", place).unwrap();
    assert_eq!(state(&s).1, want.1);
}
