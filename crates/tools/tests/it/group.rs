//! `layer.group` (R5 V3a; E1.3, D54): a group per core layer a selection touches, one undo step,
//! refusing whole, by name, what it does not take; a fill reading a layer re-arranges in that step.

use super::*;
use fantasymapcraft_base::{Arg, Explain, ObjectId};
use fantasymapcraft_doc::{CoreKind, CoreLayer, NodeKind, Payload};

use crate::scatter::{instances, island, rect};

fn r() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

/// Adds a user layer (or group) to core layer `core`, inside `parent`, and returns its id.
fn add(s: &mut Session, core: &str, name: &str, parent: Option<u64>, group: bool) -> u64 {
    let mut params = json!({"core":core,"name":name,"group":group});
    if let Some(p) = parent {
        params["parent"] = json!(p);
    }
    call(&r(), s, "layer.add", params).unwrap().value["ids"]["layer"].as_u64().unwrap()
}

/// Draws a road in user layer `layer` (the route layer when `None`) and returns its id.
fn road(s: &mut Session, y: f64, layer: Option<u64>) -> u64 {
    let mut params = json!({"class":"road","steps":[[10, y],[190, y]]});
    if let Some(l) = layer {
        params["layer"] = json!(l);
    }
    call(&r(), s, "route.draw", params).unwrap().value["ids"]["object"].as_u64().unwrap()
}

fn core(s: &Session, kind: CoreKind) -> CoreLayer {
    s.map().unwrap().layer(kind).unwrap().clone()
}

/// The objects of user layer `layer` in `core`, bottom first.
fn objects(core: &CoreLayer, layer: u64) -> Vec<u64> {
    core.nodes.iter().find(|n| n.id.0.raw() == layer).unwrap().objects().iter().map(|o| o.raw()).collect()
}

fn groups(s: &Session) -> usize {
    s.map().unwrap().layers().iter().flat_map(|c| &c.nodes).filter(|n| matches!(n.kind, NodeKind::Group)).count()
}

/// A world with two roads in a places layer "A", one in a layer "B" above it, an empty layer "C"
/// above that, and two symbols in the terrain layer: (session, [road in A, road in B, road in A
/// left out, symbol, symbol], A, B).
fn selection() -> (Session, [u64; 5], u64, u64) {
    let mut s = symbol_session();
    let (a, b) = (add(&mut s, "world.places", "A", None, false), add(&mut s, "world.places", "B", None, false));
    let (in_a, in_b, left) = (road(&mut s, 20.0, Some(a)), road(&mut s, 40.0, Some(b)), road(&mut s, 60.0, Some(a)));
    add(&mut s, "world.places", "C", None, false);
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let hill = place(&mut s, json!({"slot":"terrain.hill","x":9,"y":5}));
    (s, [in_a, in_b, left, peak, hill], a, b)
}

/// E1.3: a selection over two core layers and two user layers in one of them makes one group per
/// core layer, each holding one layer of its name with that core layer's objects in their order,
/// above the topmost layer they came from; no object changes core layer, id or content.
#[test]
fn a_selection_across_layers_makes_one_group_per_layer() {
    let (mut s, [in_a, in_b, left, peak, hill], a, b) = selection();
    let before = s.map().unwrap().clone();
    let water = core(&s, CoreKind::WorldWater);
    let out = call(&r(), &mut s, "layer.group", json!({"ids":[hill, in_b, peak, in_a],"name":"  Trade  "})).unwrap().value;
    let made = out["groups"].as_array().unwrap();
    assert_eq!(made.len(), 2, "one group per core layer touched: {out}");
    let mut seen = Vec::new();
    for (kind, members) in [(CoreKind::WorldPlaces, vec![in_a, in_b]), (CoreKind::WorldTerrain, vec![peak, hill])] {
        let entry = made.iter().find(|g| g["core"] == kind.id()).unwrap_or_else(|| panic!("{kind:?}: {out}"));
        let (group, layer) = (entry["group"].as_u64().unwrap(), entry["layer"].as_u64().unwrap());
        let c = core(&s, kind);
        let at = |id: u64| c.nodes.iter().position(|n| n.id.0.raw() == id).unwrap();
        let (g, l) = (&c.nodes[at(group)], &c.nodes[at(layer)]);
        assert!(matches!(g.kind, NodeKind::Group) && g.name == "Trade", "{kind:?}: a group, named as asked (trimmed)");
        assert!(l.name == "Trade" && l.parent == Some(g.id), "{kind:?}: one layer of its name in it");
        assert_eq!(c.nodes.iter().filter(|n| n.parent == Some(g.id)).count(), 1, "{kind:?}: and only that");
        assert_eq!(objects(&c, layer), members, "{kind:?}: the members, in their stacking order");
        // The topmost layer touched: B among the places layers, the terrain layer's own.
        let top = before.layer(kind).unwrap().nodes.iter().rposition(|n| n.objects().iter().any(|o| members.contains(&o.raw()))).unwrap();
        let top = &before.layer(kind).unwrap().nodes[top];
        assert_eq!((at(group), at(layer)), (at(top.id.0.raw()) + 1, at(top.id.0.raw()) + 2), "{kind:?}: directly above the topmost layer touched");
        assert_eq!(g.parent, top.parent, "{kind:?}: beside it, in its group");
        for &m in &members {
            let id = ObjectId::from_raw(m).unwrap();
            assert_eq!(s.map().unwrap().object(id).unwrap().content(), before.object(id).unwrap().content(), "object {m} is unchanged");
        }
        seen.push(group);
    }
    assert_eq!(objects(&core(&s, CoreKind::WorldPlaces), a), vec![left], "what was not selected stays");
    assert!(objects(&core(&s, CoreKind::WorldPlaces), b).is_empty());
    assert_eq!(core(&s, CoreKind::WorldWater), water, "an untouched core layer gets no group");
    assert_ne!(seen[0], seen[1]);
}

#[test]
fn grouping_is_one_undo_step_and_undo_and_redo_restore_each_hash() {
    let (mut s, [in_a, in_b, _, peak, _], ..) = selection();
    let (before, steps) = (hash(&s), s.history().len());
    call(&r(), &mut s, "layer.group", json!({"ids":[in_a, in_b, peak],"name":"Trade"})).unwrap();
    let grouped = hash(&s);
    assert_ne!(grouped, before);
    assert_eq!(s.history().len(), steps + 1, "one undo step");
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "undo restores the hash");
    call(&r(), &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), grouped, "redo restores the grouped hash");
}

/// One member that is locked or not groupable, in a selection over several core layers, refuses
/// the whole command: no group in any core layer, the map unchanged, no undo step.
#[test]
fn a_refused_member_in_a_selection_across_core_layers_commits_nothing() {
    let (mut s, [in_a, in_b, _, peak, hill], ..) = selection();
    call(&r(), &mut s, "land.fill_polygon", json!({"rings":[[[0, 0], [10, 0], [10, 10], [0, 10]]]})).unwrap();
    let land = call(&r(), &mut s, "object.list", json!({"core":"world.land"})).unwrap().value["objects"][0]["id"].as_u64().unwrap();
    call(&r(), &mut s, "object.set_locked", json!({"ids":[hill],"locked":true})).unwrap();
    for (bad, said) in [(hill, "is locked"), (land, "painted land or water")] {
        let (before, steps, made) = (hash(&s), s.history().len(), groups(&s));
        let refused = call(&r(), &mut s, "layer.group", json!({"ids":[in_a, peak, in_b, bad],"name":"Trade"})).unwrap_err();
        let message = refused.message();
        assert!(message.english().contains(said), "{:?}", message.english());
        assert_eq!(message.args().find(|(n, _)| *n == "id").map(|(_, a)| a.clone()), Some(Arg::Literal(bad.to_string())), "named by id");
        assert_eq!((hash(&s), s.history().len(), groups(&s)), (before, steps, made), "nothing committed");
    }
}

/// Fill symbols, tombstones and junctions, painted land, water and marks and fill areas are refused
/// by name, and so are locked objects, objects in locked layers, groups and core layers.
#[test]
fn fill_instances_and_junctions_are_refused_by_name() {
    let (mut s, land, lake) = island();
    let fill = call(&r(), &mut s, "scatter.fill", crate::scatter::forest(json!([rect(0.0, 0.0, 100.0, 100.0)]), 3)).unwrap().value["fill"].as_u64().unwrap();
    let trees: Vec<u64> = instances(&s, fill).keys().copied().collect();
    let (tree, gone) = (trees[0], trees[1]);
    call(&r(), &mut s, "object.delete", json!({"ids":[gone]})).unwrap();
    let main = road(&mut s, 150.0, None);
    call(&r(), &mut s, "route.draw", json!({"class":"road","steps":[[100,190],[100,150.5]],"ends":{"last":{"route":{"id":main,"reach":1}}}})).unwrap();
    let junction = call(&r(), &mut s, "object.list", json!({"core":"world.places"})).unwrap().value["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["kind"] == "junctions")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let samples: Vec<Value> = (0..12).map(|i| json!({"t_ms": 8.0 * i as f64, "x": 20.0 + i as f64, "y": 20.0, "scale": 0.5})).collect();
    let stroke = json!({"new":{"kind":"mark_group","core":"world.land"},"brush":{"id":"solid-rough","version":1},"mode":"add","input":{"device":"mouse","samples":samples}});
    let marks = call(&r(), &mut s, "brush.stroke", stroke).unwrap().value["ids"]["object"].as_u64().unwrap();
    let locked = place(&mut s, json!({"slot":"terrain.hill","x":30,"y":30}));
    call(&r(), &mut s, "object.set_locked", json!({"ids":[locked],"locked":true})).unwrap();
    let shut = add(&mut s, "world.places", "Shut", None, false);
    let in_shut = road(&mut s, 30.0, Some(shut));
    let folder = add(&mut s, "world.places", "Folder", None, true);
    let inner = add(&mut s, "world.places", "Inner", Some(folder), false);
    let in_folder = road(&mut s, 50.0, Some(inner));
    let free = place(&mut s, json!({"slot":"terrain.mountain","x":40,"y":40}));
    let lock = |s: &mut Session, params: Value| call(&r(), s, "layer.set_locked", params).unwrap();
    lock(&mut s, json!({"layer":shut,"on":true}));
    lock(&mut s, json!({"layer":folder,"on":true}));
    let cases = [
        (tree, "symbol of a fill"),
        (gone, "tombstone"),
        (fill, "fill area"),
        (junction, "road junction"),
        (land, "painted land or water"),
        (lake, "painted land or water"),
        (marks, "painted marks"),
        (locked, "is locked"),
        (in_shut, "layer “Shut”, which is locked"),
        (in_folder, "group “Folder”, which is locked"),
    ];
    let check = |s: &mut Session, bad: u64, said: &str| {
        let (before, steps) = (hash(s), s.history().len());
        let refused = call(&r(), s, "layer.group", json!({"ids":[main, bad],"name":"Kept"})).unwrap_err();
        let message = refused.message();
        assert!(message.english().contains(said), "{bad}: {:?} does not say {said:?}", message.english());
        assert_eq!(message.args().find(|(n, _)| *n == "id").map(|(_, a)| a.clone()), Some(Arg::Literal(bad.to_string())), "{bad}: named by id");
        assert_eq!((hash(s), s.history().len()), (before, steps), "{bad}: nothing staged");
    };
    for (bad, said) in cases {
        check(&mut s, bad, said);
    }
    lock(&mut s, json!({"core":"world.terrain","on":true}));
    check(&mut s, free, "Terrain layer, which is locked");
}

/// D110, C11: a road grouped out of the layer a forest keeps off leaves that layer, so the forest
/// re-arranges over where the road was in the same step, and one undo restores both.
#[test]
fn grouping_a_road_out_of_a_layer_a_fill_keeps_off_re_arranges_the_fill_and_undo_restores_it() {
    let (mut s, ..) = island();
    let a = add(&mut s, "world.places", "Roads A", None, false);
    let main = road(&mut s, 150.0, Some(a));
    let ask = json!({"polygon":[rect(0.0, 0.0, 200.0, 200.0)],"mix":[{"slot":"terrain.mountain"}],"spacing":8,"seed":3,"avoid":[{"layer":a}]});
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    // Live trees within 2 map units of the road's row.
    let near = |s: &Session| {
        instances(s, fill)
            .values()
            .filter(|(_, x, p)| !p.tombstone && (x.point().to_mu().1.0 - 150.0).abs() < 2.0 && (20.0..=180.0).contains(&x.point().to_mu().0.0))
            .count()
    };
    let (before, trees, steps) = (hash(&s), instances(&s, fill), s.history().len());
    assert_eq!(near(&s), 0, "the forest keeps off the road");
    let out = call(&r(), &mut s, "layer.group", json!({"ids":[main],"name":"Old road"})).unwrap().value;
    assert!(near(&s) > 0, "the forest grew over where the road was: {out}");
    assert_eq!(s.history().len(), steps + 1, "in the grouping's one undo step");
    let (grouped, grown) = (hash(&s), instances(&s, fill));
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "undo restores the hash");
    assert_eq!(instances(&s, fill), trees, "and the trees");
    call(&r(), &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), grouped, "redo gives the grouped map back");
    assert_eq!(instances(&s, fill), grown, "the forest grown over the road, from the step's patches");
}

/// The groups node `layer` is in, in `core`.
fn groups_of(core: &CoreLayer, layer: fantasymapcraft_doc::LayerId) -> Vec<u64> {
    let up = |id: &fantasymapcraft_doc::LayerId| core.node(*id).and_then(|n| n.parent);
    std::iter::successors(up(&layer), up).map(|g| g.0.raw()).collect()
}

/// The new group goes under the deepest group holding every layer touched, so no member gains a
/// group (its opacity, visibility or lock) it was not in: a selection from a top-level layer and
/// from a layer in a translucent group is grouped at the top level, above that group's branch; one
/// from two layers in that group, inside it.
#[test]
fn a_group_goes_under_the_group_holding_every_touched_layer() {
    for inside in [false, true] {
        let mut s = symbol_session();
        let a = add(&mut s, "world.places", "A", None, false);
        let p = add(&mut s, "world.places", "P", None, true);
        let (p1, p2) = (add(&mut s, "world.places", "P1", Some(p), false), add(&mut s, "world.places", "P2", Some(p), false));
        add(&mut s, "world.places", "C", None, false);
        call(&r(), &mut s, "layer.set_opacity", json!({"layer":p,"opacity":40})).unwrap();
        let (low, high) =
            if inside { (road(&mut s, 20.0, Some(p1)), road(&mut s, 40.0, Some(p2))) } else { (road(&mut s, 20.0, Some(a)), road(&mut s, 40.0, Some(p1))) };
        let before = core(&s, CoreKind::WorldPlaces);
        let had: Vec<Vec<u64>> =
            [low, high].iter().map(|&o| groups_of(&before, before.nodes.iter().find(|n| n.objects().iter().any(|i| i.raw() == o)).unwrap().id)).collect();
        let out = call(&r(), &mut s, "layer.group", json!({"ids":[low, high],"name":"Kept"})).unwrap().value;
        let (group, layer) = (out["groups"][0]["group"].as_u64().unwrap(), out["groups"][0]["layer"].as_u64().unwrap());
        let c = core(&s, CoreKind::WorldPlaces);
        let new = c.nodes.iter().find(|n| n.id.0.raw() == layer).unwrap().id;
        let now: Vec<u64> = groups_of(&c, new).into_iter().filter(|&g| g != group).collect();
        let common: Vec<u64> = had[0].iter().copied().filter(|g| had[1].contains(g)).collect();
        assert_eq!(now, common, "inside {inside}: under the groups every member was in, and no other");
        // Directly above the branch holding the topmost touched layer: P2 itself, or P's last node.
        let at = |id: u64| c.nodes.iter().position(|n| n.id.0.raw() == id).unwrap();
        assert_eq!(at(group), at(p2) + 1, "inside {inside}: directly above the branch");
    }
}

/// A grouping whose edit or undo would pass the session's edit limit is refused whole: the map,
/// its history and its groups unchanged; a smaller one under the same limit commits.
#[test]
fn grouping_past_the_edit_limit_commits_nothing() {
    let mut s = symbol_session().with_edit_limit(20_000).unwrap();
    let ids: Vec<u64> = (0..200).map(|i| place(&mut s, json!({"slot":"terrain.mountain","x":i % 20,"y":i / 20}))).collect();
    let (before, steps, made) = (hash(&s), s.history().len(), groups(&s));
    let refused = call(&r(), &mut s, "layer.group", json!({"ids":ids,"name":"Peaks"})).unwrap_err();
    assert!(refused.message().english().contains("too large"), "{:?}", refused.message().english());
    assert_eq!((hash(&s), s.history().len(), groups(&s)), (before, steps, made), "nothing committed");
    call(&r(), &mut s, "layer.group", json!({"ids":ids[..10],"name":"Peaks"})).unwrap();
    assert_eq!(groups(&s), made + 1, "a grouping that fits commits");
}

/// `layer::groupable`, the one list the command and the editor share: symbols placed by hand,
/// lines, labels, realms, the compass and the scale bar, and nothing else.
#[test]
fn groupable_takes_symbols_lines_labels_realms_the_compass_and_the_scale_bar_only() {
    use fantasymapcraft_doc::{Align, Decoration, Frame, Label, LabelAnchor, LabelOverrides, PackItemRef, RefId, ScaleBar};
    use fantasymapcraft_geom::GridPoint;
    let (mut s, land, lake) = island();
    let fill = call(&r(), &mut s, "scatter.fill", crate::scatter::forest(json!([rect(0.0, 0.0, 100.0, 100.0)]), 3)).unwrap().value["fill"].as_u64().unwrap();
    let trees: Vec<u64> = instances(&s, fill).keys().copied().collect();
    call(&r(), &mut s, "object.delete", json!({"ids":[trees[1]]})).unwrap();
    let main = road(&mut s, 150.0, None);
    call(&r(), &mut s, "route.draw", json!({"class":"road","steps":[[100,190],[100,150.5]],"ends":{"last":{"route":{"id":main,"reach":1}}}})).unwrap();
    let junction = call(&r(), &mut s, "object.list", json!({"core":"world.places"})).unwrap().value["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["kind"] == "junctions")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let river = call(&r(), &mut s, "river.draw", json!({"steps":[[5,5],[30,8]],"seed":2})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let realm =
        call(&r(), &mut s, "realm.draw", json!({"name":"West","colour":"realm_1","rings":[[[0,0],[20,0],[20,20],[0,20]]]})).unwrap().value["ids"]["object"]
            .as_u64()
            .unwrap();
    let samples: Vec<Value> = (0..12).map(|i| json!({"t_ms": 8.0 * i as f64, "x": 20.0 + i as f64, "y": 20.0, "scale": 0.5})).collect();
    let stroke = json!({"new":{"kind":"mark_group","core":"world.land"},"brush":{"id":"solid-rough","version":1},"mode":"add","input":{"device":"mouse","samples":samples}});
    let marks = call(&r(), &mut s, "brush.stroke", stroke).unwrap().value["ids"]["object"].as_u64().unwrap();
    let symbol = place(&mut s, json!({"slot":"terrain.hill","x":30,"y":30}));
    let payload = |id: u64| s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().payload().clone();
    let at = GridPoint::new(0, 0);
    let rid = |t: &str| RefId::new(t).unwrap();
    let label = Label {
        text: "Westmarch".into(),
        style: rid("names.sea"),
        anchor: LabelAnchor::Point(at),
        align: Align::Centre,
        overrides: LabelOverrides::default(),
        leader: None,
    };
    let cases = [
        ("a symbol placed by hand", payload(symbol), true),
        ("a river", payload(river), true),
        ("a road", payload(main), true),
        ("a realm", payload(realm), true),
        ("a label", Payload::Label(label), true),
        ("the scale bar", Payload::Decoration(Decoration::ScaleBar(ScaleBar { at, length_mu: 100.0, divisions: 4, style: rid("bar.plain") })), true),
        (
            "the frame",
            Payload::Decoration(Decoration::Frame(Frame {
                frame: PackItemRef { pack: rid("core"), id: rid("frame.vines") },
                inset_mu: 5.0,
                thickness: None,
                corners: None,
                outside: None,
            })),
            false,
        ),
        ("a fill's symbol", payload(trees[0]), false),
        ("a tombstone", payload(trees[1]), false),
        ("a fill area", payload(fill), false),
        ("a junction", payload(junction), false),
        ("land", payload(land), false),
        ("water", payload(lake), false),
        ("marks", payload(marks), false),
    ];
    for (what, p, takes) in cases {
        assert_eq!(fantasymapcraft_tools::layer::groupable(&p), takes, "{what}");
    }
}
