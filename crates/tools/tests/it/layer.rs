//! `layer.set_opacity`, `layer.rename` and `layer.reorder` (R5 LO1, V3a; E1.4): opacity applies to the composed
//! layer, changes the picture and no object, is one undo step, and refuses locks and hostile values.

use super::*;
use fantasymapcraft_base::{Arg, Explain};

/// Adds a user layer or group to the land layer (inside `parent`) and returns its id.
fn add_layer(s: &mut Session, name: &str, parent: Option<u64>, group: bool) -> u64 {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut params = json!({"core":"world.land","name":name,"group":group});
    if let Some(p) = parent {
        params["parent"] = json!(p);
    }
    call(&r, s, "layer.add", params).unwrap().value["ids"]["layer"].as_u64().unwrap()
}

fn set_opacity(s: &mut Session, layer: u64, opacity: u8) {
    let r = fantasymapcraft_tools::registry().unwrap();
    call(&r, s, "layer.set_opacity", json!({"layer":layer,"opacity":opacity})).unwrap();
}

/// A 512-pixel square preview of map units 0 to 64 each way: its RGBA bytes.
fn picture(s: &mut Session) -> Vec<u8> {
    let r = fantasymapcraft_tools::registry().unwrap();
    let out = call(&r, s, "render.preview", json!({"area":{"x0":0,"y0":0,"x1":64,"y1":64},"max_side":512})).unwrap();
    out.image.unwrap().rgba().to_vec()
}

/// The pixel at map point (`x`, `y`) of a [`picture`].
fn at(picture: &[u8], x: f64, y: f64) -> [u8; 4] {
    let i = ((y * 8.0) as usize * 512 + (x * 8.0) as usize) * 4;
    picture[i..i + 4].try_into().unwrap()
}

#[test]
fn opacity_applies_to_the_composed_layer_not_each_object() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let wash = add_layer(&mut s, "Wash", None, false);
    // Two overlapping areas in one layer: west 0–40, east 20–60.
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[0,0],[40,0],[40,40],[0,40]]],"layer":wash})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[20,0],[60,0],[60,40],[20,40]]],"layer":wash})).unwrap();
    let opaque = picture(&mut s);
    set_opacity(&mut s, wash, 50);
    let half = picture(&mut s);
    let (west, both, east, bare) = ((10.0, 20.0), (30.0, 20.0), (50.0, 20.0), (30.0, 56.0));
    let px = |p: &[u8], (x, y): (f64, f64)| at(p, x, y);
    assert_eq!(px(&half, both), px(&half, west), "the overlap does not show through: the layer is composed first");
    assert_eq!(px(&half, both), px(&half, east));
    assert_ne!(px(&half, west), px(&opaque, west), "the layer is fainter");
    assert_ne!(px(&half, west), px(&half, bare), "and still drawn");
    assert_eq!(px(&half, bare), px(&opaque, bare), "outside the layer nothing changed");
}

#[test]
fn opacity_changes_the_picture_and_no_object() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[0,0],[40,0],[40,40],[0,40]]]})).unwrap();
    let layer = s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().insert_into.0.raw();
    let before = s.map().unwrap().clone();
    let drawn = picture(&mut s);
    set_opacity(&mut s, layer, 30);
    let after = s.map().unwrap().clone();
    assert_ne!(before.semantic_hash(), after.semantic_hash(), "the opacity is stored");
    assert!(before.objects().changed_ids(after.objects()).is_empty(), "no object's bytes changed");
    let faded = picture(&mut s);
    assert_ne!(faded, drawn, "the picture changed");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before.semantic_hash(), "one undo step restores the semantic hash");
    assert_eq!(picture(&mut s), drawn, "and the picture");
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), after.semantic_hash());
    assert_eq!(picture(&mut s), faded);
}

#[test]
fn a_locked_layer_group_or_core_layer_refuses_opacity_naming_the_lock() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let group = add_layer(&mut s, "Borders", None, true);
    let layer = add_layer(&mut s, "Old", Some(group), false);
    let lock = |s: &mut Session, params: Value, on: bool| {
        let mut params = params;
        params["on"] = json!(on);
        call(&r, s, "layer.set_locked", params).unwrap();
    };
    let cases = [
        (json!({"layer":layer}), layer, "The layer “Old” is locked."),
        (json!({"layer":group}), layer, "The layer “Old” is in the group “Borders”, which is locked."),
        (json!({"layer":group}), group, "The group “Borders” is locked."),
        (json!({"core":"world.land"}), layer, "The Land layer is locked."),
    ];
    for (locked, target, said) in cases {
        lock(&mut s, locked.clone(), true);
        for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Agent] {
            let before = hash(&s);
            let params = json!({"layer":target,"opacity":40});
            let refused = r.invoke(&mut s, "layer.set_opacity", params, &Authority::without_files(caller), &CancelToken::new(), &NoProgress).unwrap_err();
            let message = refused.message();
            assert!(message.english().contains(said), "{caller:?}: {:?} does not say {said:?}", message.english());
            let id = message.args().find(|(n, _)| *n == "layer").map(|(_, a)| a.clone());
            assert_eq!(id, Some(Arg::Literal(target.to_string())), "{caller:?}: the layer's id is a field for agents");
            assert_eq!(hash(&s), before);
        }
        lock(&mut s, locked, false);
    }
    set_opacity(&mut s, layer, 40);
}

#[test]
fn hostile_opacity_values_are_refused_before_any_work() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let layer = add_layer(&mut s, "Wash", None, false);
    // The schema agents read says what `check` takes: whole percent up to 100, not a byte's 255.
    let spec = fantasymapcraft_tools::layer::SPECS.iter().find(|s| s.id == "layer.set_opacity").unwrap();
    let schema = serde_json::to_value(spec.params.schema()).unwrap();
    assert_eq!(schema["properties"]["opacity"]["maximum"], json!(100), "{schema}");
    let before = hash(&s);
    let steps = s.history().len();
    for params in [
        json!({"layer":layer,"opacity":101}),
        json!({"layer":layer,"opacity":255}),
        json!({"layer":layer,"opacity":256}),
        json!({"layer":layer,"opacity":-1}),
        json!({"layer":layer,"opacity":50.5}),
        json!({"layer":layer,"opacity":1e300}),
        json!({"layer":layer,"opacity":"50"}),
        json!({"layer":layer,"opacity":null}),
        json!({"layer":layer}),
        json!({"layer":0,"opacity":50}),
        json!({"layer":-3,"opacity":50}),
        json!({"layer":"world.land","opacity":50}),
        json!({"layer":u64::MAX,"opacity":50}),
        json!({"layer":layer,"opacity":50,"blend":"multiply"}),
    ] {
        let refused = call(&r, &mut s, "layer.set_opacity", params.clone());
        assert!(refused.is_err(), "{params} was accepted");
        assert_eq!(hash(&s), before, "{params} changed the map");
        assert_eq!(s.history().len(), steps, "{params} made an undo step");
    }
}

/// The land layer's user layers and groups, bottom to top, by name.
fn names(s: &Session) -> Vec<String> {
    s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes.iter().map(|n| n.name.clone()).collect()
}

fn reorder(s: &mut Session, layer: u64, sibling: u64, place: &str) -> Result<Outcome, Refusal> {
    call(&fantasymapcraft_tools::registry().unwrap(), s, "layer.reorder", json!({"layer":layer,"sibling":sibling,"place":place}))
}

/// E1.4's rename: a user layer or group takes a new, trimmed name in one undo step; a locked one,
/// one in a locked group or core layer, and an empty name are refused, naming the lock.
#[test]
fn a_layer_or_group_is_renamed_in_one_undo_step_and_a_locked_one_refuses() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let group = add_layer(&mut s, "Borders", None, true);
    let layer = add_layer(&mut s, "Old", Some(group), false);
    for (target, name) in [(layer, "  Old roads "), (group, "Kingdoms")] {
        let (before, steps) = (hash(&s), s.history().len());
        let out = call(&r, &mut s, "layer.rename", json!({"layer":target,"name":name})).unwrap().value;
        let renamed = hash(&s);
        assert!(names(&s).contains(&name.trim().to_owned()), "{out}");
        assert_eq!(s.history().len(), steps + 1, "one undo step");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before);
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), renamed);
    }
    let cases = [
        (json!({"layer":layer}), layer, "The layer “Old roads” is locked."),
        (json!({"layer":group}), layer, "The layer “Old roads” is in the group “Kingdoms”, which is locked."),
        (json!({"layer":group}), group, "The group “Kingdoms” is locked."),
        (json!({"core":"world.land"}), group, "The Land layer is locked."),
    ];
    for (locked, target, said) in cases {
        let mut on = locked.clone();
        on["on"] = json!(true);
        call(&r, &mut s, "layer.set_locked", on).unwrap();
        let before = hash(&s);
        let refused = call(&r, &mut s, "layer.rename", json!({"layer":target,"name":"New"})).unwrap_err();
        assert!(refused.message().english().contains(said), "{:?} does not say {said:?}", refused.message().english());
        assert_eq!(hash(&s), before);
        let mut off = locked;
        off["on"] = json!(false);
        call(&r, &mut s, "layer.set_locked", off).unwrap();
    }
    for name in ["", "   ", &"x".repeat(257)] {
        assert!(call(&r, &mut s, "layer.rename", json!({"layer":layer,"name":name})).is_err(), "{name:?} was accepted");
    }
    // The length is the trimmed name's.
    let longest = "x".repeat(256);
    call(&r, &mut s, "layer.rename", json!({"layer":layer,"name":format!("   {longest}   ")})).unwrap();
    assert!(names(&s).contains(&longest));
}

/// A reorder passes a locked sibling, which it does not change, and undo and redo stay exact; a
/// locked group the two share, or their core layer, refuses it, named; an unknown sibling is said
/// to be unknown.
#[test]
fn a_reorder_passes_a_locked_sibling_and_a_locked_parent_or_core_layer_refuses_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let g = add_layer(&mut s, "G", None, true);
    let (a, b) = (add_layer(&mut s, "a", Some(g), false), add_layer(&mut s, "b", Some(g), false));
    let lock = |s: &mut Session, params: Value| call(&r, s, "layer.set_locked", params).unwrap();
    lock(&mut s, json!({"layer":b,"on":true}));
    let before = hash(&s);
    reorder(&mut s, a, b, "above").unwrap();
    let moved = hash(&s);
    assert_ne!(moved, before);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), moved, "the sibling's lock kept through undo and redo");
    lock(&mut s, json!({"layer":b,"on":false}));
    for (locked, said) in
        [(json!({"layer":g}), "The layer “a” is in the group “G”, which is locked."), (json!({"core":"world.land"}), "The Land layer is locked.")]
    {
        let mut on = locked.clone();
        on["on"] = json!(true);
        lock(&mut s, on);
        let before = hash(&s);
        let refused = reorder(&mut s, a, b, "below").unwrap_err();
        assert!(refused.message().english().contains(said), "{:?} does not say {said:?}", refused.message().english());
        assert_eq!(hash(&s), before);
        let mut off = locked;
        off["on"] = json!(false);
        lock(&mut s, off);
    }
    let unknown = reorder(&mut s, a, 999_999, "below").unwrap_err();
    assert!(unknown.message().english().contains("is not a user layer or group of this map"), "{:?}", unknown.message().english());
}

/// #175: a layer or group added to a group goes on top of what is in it, also with others over the group, and the group moves
/// with all that is in it as one run, past nodes in both directions; `doc` checks the list after every `NodeMove`, so a step that
/// put a child before its parent would refuse the command. A locked layer inside refuses the move, named.
#[test]
fn a_layer_added_to_a_group_joins_it_and_the_group_moves_whole() {
    // Bottom to top: Land (the core layer's own), G, g1 (in G), H (in G), h1 (in H), A, B.
    let build = || {
        let mut s = session();
        let g = add_layer(&mut s, "G", None, true);
        let a = add_layer(&mut s, "A", None, false);
        add_layer(&mut s, "g1", Some(g), false);
        let h = add_layer(&mut s, "H", Some(g), true);
        let h1 = add_layer(&mut s, "h1", Some(h), false);
        let b = add_layer(&mut s, "B", None, false);
        (s, g, a, b, h1)
    };
    let first = names(&build().0)[0].clone();
    assert_eq!(names(&build().0)[1..], ["G", "g1", "H", "h1", "A", "B"]);
    for (sibling, place, expected) in
        [("B", "above", ["A", "B", "G", "g1", "H", "h1"]), ("A", "below", ["G", "g1", "H", "h1", "A", "B"]), ("A", "above", ["A", "G", "g1", "H", "h1", "B"])]
    {
        let (mut s, g, a, b, _) = build();
        let target = if sibling == "A" { a } else { b };
        reorder(&mut s, g, target, place).unwrap_or_else(|e| panic!("G {place} {sibling}: {:?}", e.message().english()));
        let mut want = vec![first.clone()];
        want.extend(expected.iter().map(|n| (*n).to_owned()));
        assert_eq!(names(&s), want, "G {place} {sibling}");
    }
    // And down: to the bottom, beneath the core layer's own.
    let (mut s, g, ..) = build();
    let own = s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().insert_into.0.raw();
    reorder(&mut s, g, own, "below").unwrap();
    assert_eq!(names(&s), ["G", "g1", "H", "h1", first.as_str(), "A", "B"]);
    let (mut s, g, _, b, h1) = build();
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "layer.set_locked", json!({"layer":h1,"on":true})).unwrap();
    let before = hash(&s);
    let refused = reorder(&mut s, g, b, "above").unwrap_err();
    assert!(refused.message().english().contains("“h1” is locked"), "{:?}", refused.message().english());
    assert_eq!(hash(&s), before);
}

/// Moving a node up past a sibling and back down again, or down and back up, gives the list it
/// started from.
#[test]
fn reordering_up_then_down_returns_the_same_list() {
    let mut s = session();
    let a = add_layer(&mut s, "A", None, false);
    let g = add_layer(&mut s, "G", None, true);
    add_layer(&mut s, "g1", Some(g), false);
    add_layer(&mut s, "B", None, false);
    let (start, before) = (names(&s), hash(&s));
    for (moved, sibling, there, back) in [(a, g, "above", "below"), (g, a, "below", "above")] {
        reorder(&mut s, moved, sibling, there).unwrap();
        assert_ne!(names(&s), start, "{there}: it moved");
        reorder(&mut s, moved, sibling, back).unwrap();
        assert_eq!(names(&s), start, "{there} then {back}");
        assert_eq!(hash(&s), before);
    }
}

#[test]
fn reorder_undo_and_redo_restore_each_hash() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let g = add_layer(&mut s, "G", None, true);
    add_layer(&mut s, "A", None, false);
    add_layer(&mut s, "g1", Some(g), false);
    let b = add_layer(&mut s, "B", None, false);
    let (before, steps) = (hash(&s), s.history().len());
    reorder(&mut s, g, b, "above").unwrap();
    let moved = hash(&s);
    assert_ne!(moved, before);
    assert_eq!(s.history().len(), steps + 1, "several moves, one undo step");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), moved);
}
