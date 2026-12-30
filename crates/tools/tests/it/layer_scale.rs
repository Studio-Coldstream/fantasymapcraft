//! D181: synthetic maps exercise the complete size chain through the registry.
use super::*;
use fantasymapcraft_doc::{CoreKind, Map};

fn layer(s: &Session, core: CoreKind) -> u64 {
    s.map().unwrap().layer(core).unwrap().insert_into.0.raw()
}
fn set(r: &Registry, s: &mut Session, layer: u64, multiplier: f64) -> Outcome {
    call(r, s, "layer.set_size_multiplier", json!({"layer":layer,"multiplier":multiplier})).unwrap()
}
fn widths(s: &Session, map: &Map) -> (f64, i64) {
    use fantasymapcraft_derive::*;
    let cancel = CancelToken::new();
    let built = build_display_list(
        View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
        s.look().unwrap(),
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap();
    let mut stack: Vec<_> = built.list.items().iter().collect();
    let (mut symbol, mut name) = (0.0, 0);
    while let Some(item) = stack.pop() {
        match item {
            Item::Group { items, .. } => stack.extend(items.iter()),
            Item::Instance { xform, .. } => symbol = xform.get()[0].abs(),
            Item::Glyphs { run } => {
                let b = run.ink().bounds().unwrap();
                name = b.max().x - b.min().x;
            }
            _ => {}
        }
    }
    (symbol, name)
}
#[test]
fn layers_and_nested_groups_draw_larger_symbols_and_names_and_select_their_extents() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(super::label::test_fonts());
    let mut groups = Vec::new();
    let mut layers = Vec::new();
    for core in ["world.terrain", "world.names"] {
        let parent = call(&r, &mut s, "layer.add", json!({"core":core,"name":"Outer","group":true})).unwrap().value["ids"]["layer"].as_u64().unwrap();
        let group =
            call(&r, &mut s, "layer.add", json!({"core":core,"parent":parent,"name":"Inner","group":true})).unwrap().value["ids"]["layer"].as_u64().unwrap();
        let layer = call(&r, &mut s, "layer.add", json!({"core":core,"parent":group,"name":"Content"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
        groups.push((parent, group));
        layers.push(layer);
    }
    let symbol = place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0,"layer":layers[0]}));
    call(&r, &mut s, "label.add", json!({"text":"Highwatch","style":"names.default","anchor":{"point":[0,200]},"layer":layers[1]})).unwrap();
    let original = widths(&s, s.map().unwrap());
    let before = hash(&s);
    for &id in &layers {
        set(&r, &mut s, id, 2.0);
    }
    let bigger = widths(&s, s.map().unwrap());
    assert!(bigger.0 > original.0 && bigger.1 > original.1);
    let described = call(&r, &mut s, "object.describe", json!({"id":symbol})).unwrap().value;
    assert!(described["effective_scale"].as_f64().unwrap() > 1.0);
    for &(outer, inner) in &groups {
        set(&r, &mut s, inner, 2.0);
        set(&r, &mut s, outer, 1.5);
    }
    let nested = widths(&s, s.map().unwrap());
    assert!(nested.0 > bigger.0 && nested.1 > bigger.1);
    // Use the display list's matrix to choose a point beyond the former symbol's extent.
    let out = call(&r, &mut s, "object.at", json!({"x":nested.0*0.8,"y":-nested.0*0.8,"tolerance_mu":0})).unwrap();
    assert!(out.value["objects"].as_array().unwrap().iter().any(|o| o["id"] == symbol));
    while hash(&s) != before {
        call(&r, &mut s, "history.undo", json!({})).unwrap();
    }
    assert_eq!(widths(&s, s.map().unwrap()), original);
}
#[test]
fn layer_fill_spacing_preserves_hand_edits_holds_locks_refuses_invalid_and_undoes() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    call(&r, &mut s, "map.set_content_scale", json!({"scale":12})).unwrap();
    let group =
        call(&r, &mut s, "layer.add", json!({"core":"world.terrain","name":"Forest group","group":true})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let id = call(&r, &mut s, "layer.add", json!({"core":"world.terrain","parent":group,"name":"Forest"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let made = call(&r,&mut s,"scatter.fill",json!({"polygon":[[[-400,-400],[400,-400],[400,400],[-400,400]]],"mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":450,"adapts":true,"layer":id})).unwrap();
    let fill = made.value["fill"].as_u64().unwrap();
    let original = super::scatter::instances(&s, fill);
    let hand = *original.keys().next().unwrap();
    call(&r, &mut s, "object.transform", json!({"ids":[hand],"scale_by":1.7})).unwrap();
    let resized = super::scatter::instances(&s, fill)[&hand];
    let others: Vec<_> = original.keys().copied().filter(|id| *id != hand).take(2).collect();
    let (pin, tombstone) = (others[0], others[1]);
    call(&r, &mut s, "object.transform", json!({"ids":[pin],"flip":"on"})).unwrap();
    call(&r, &mut s, "object.delete", json!({"ids":[tombstone]})).unwrap();
    let pin_before = super::scatter::instances(&s, fill)[&pin];
    let tombstone_before = super::scatter::instances(&s, fill)[&tombstone];

    let before = hash(&s);
    set(&r, &mut s, id, 2.0);
    let coarse = super::scatter::instances(&s, fill);
    assert!(coarse.len() < original.len());
    assert_eq!(coarse[&hand], resized);
    assert_eq!(coarse[&pin], pin_before);
    assert_eq!(coarse[&tombstone], tombstone_before);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    set(&r, &mut s, group, 2.0);
    assert!(super::scatter::instances(&s, fill).len() < original.len());
    assert_eq!(super::scatter::instances(&s, fill)[&hand], resized);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    for value in [0.0, 0.099, 10.01, -1.0] {
        assert!(call(&r, &mut s, "layer.set_size_multiplier", json!({"layer":id,"multiplier":value})).is_err());
        assert_eq!(hash(&s), before);
    }
    call(&r, &mut s, "object.set_locked", json!({"ids":[fill],"locked":true})).unwrap();
    let locked = super::scatter::instances(&s, fill);
    let before = hash(&s);
    let out = set(&r, &mut s, group, 2.0);
    assert_eq!(out.value["held"], json!([fill]));
    assert!(!out.notices.is_empty());
    assert_eq!(super::scatter::instances(&s, fill), locked);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(
        r.invoke(&mut s, "layer.set_size_multiplier", json!({"layer":id,"multiplier":2}), &Authority::without_files(Caller::Mcp), &cancel, &NoProgress)
            .is_err()
    );
    assert_eq!(hash(&s), before);
}
#[test]
fn layer_size_and_fill_results_replay_from_the_journal() {
    use fantasymapcraft_testkit::memfs::MemFs;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let id = layer(&s, CoreKind::WorldTerrain);
    call(
        &r,
        &mut s,
        "scatter.fill",
        json!({"polygon":[[[-400,-400],[400,-400],[400,400],[-400,400]]],"mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":450}),
    )
    .unwrap();
    let fs = MemFs::new();
    s.attach(super::durability::owned(&fs), super::durability::options()).unwrap();
    let before = hash(&s);
    set(&r, &mut s, id, 2.0);
    let after = hash(&s);
    assert_ne!(before, after);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(super::durability::owned(&fs), None, super::durability::options()).unwrap();
    assert_eq!(hash(&recovered), after);
}

#[test]
fn grouping_preserves_drawn_size_and_undo_restores_the_exact_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let id = layer(&s, CoreKind::WorldTerrain);
    let object = place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0,"layer":id}));
    set(&r, &mut s, id, 2.0);
    let before = hash(&s);
    let drawn = widths(&s, s.map().unwrap());
    call(&r, &mut s, "layer.group", json!({"ids":[object],"name":"Mountains"})).unwrap();
    assert_eq!(widths(&s, s.map().unwrap()), drawn);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

#[test]
fn grouping_different_size_chains_refuses_without_changing_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let first = layer(&s, CoreKind::WorldTerrain);
    let second = call(&r, &mut s, "layer.add", json!({"core":"world.terrain","name":"Other"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let a = place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0,"layer":first}));
    let b = place(&mut s, json!({"slot":"terrain.mountain","x":100,"y":0,"layer":second}));
    set(&r, &mut s, first, 2.0);
    let before = hash(&s);
    let error = call(&r, &mut s, "layer.group", json!({"ids":[a,b],"name":"Mountains"})).unwrap_err();
    assert!(error.to_string().contains("Set their sizes the same first"), "{error}");
    assert_eq!(hash(&s), before);
}

#[test]
fn groups_multiply_to_the_depth_limit_and_reordering_keeps_scale() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let mut parent = None;
    let mut outer = 0;
    for _ in 0..fantasymapcraft_doc::layer::MAX_GROUP_DEPTH {
        let id = call(&r, &mut s, "layer.add", json!({"core":"world.terrain","name":"Nested","group":true,"parent":parent})).unwrap().value["ids"]["layer"]
            .as_u64()
            .unwrap();
        if parent.is_none() {
            outer = id;
        }
        set(&r, &mut s, id, 1.1);
        parent = Some(id);
    }
    let before = hash(&s);
    assert!(call(&r, &mut s, "layer.add", json!({"core":"world.terrain","name":"Too deep","group":true,"parent":parent})).is_err());
    assert_eq!(hash(&s), before);
    let id = call(&r, &mut s, "layer.add", json!({"core":"world.terrain","name":"Content","parent":parent})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0,"layer":id}));
    let nested = widths(&s, s.map().unwrap());
    let map = s.map().unwrap().clone();
    let mut plain = map.clone();
    for node in &map.layer(CoreKind::WorldTerrain).unwrap().nodes {
        plain = plain.with_node_size_multiplier(node.id, None).unwrap();
    }
    let original = widths(&s, &plain);
    assert!((nested.0 / original.0 - (0..fantasymapcraft_doc::layer::MAX_GROUP_DEPTH).fold(1.0, |scale, _| scale * 1.1)).abs() < 1e-10);
    let sibling = layer(&s, CoreKind::WorldTerrain);
    call(&r, &mut s, "layer.reorder", json!({"layer":outer,"sibling":sibling,"place":"below"})).unwrap();
    assert_eq!(widths(&s, s.map().unwrap()), nested);
}

#[test]
fn a_keep_after_a_size_changed_is_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for change_map in [false, true] {
        let mut s = symbol_session();
        let id = layer(&s, CoreKind::WorldTerrain);
        let mut params =
            json!({"polygon":[[[-100,-100],[100,-100],[100,100],[-100,100]]],"mix":[{"slot":"terrain.mountain"}],"spacing":10,"keep_on_land":false,"seed":571});
        let shown = call(&r, &mut s, "scatter.preview", json!({"fill":params})).unwrap();
        if change_map {
            call(&r, &mut s, "map.set_content_scale", json!({"scale":2})).unwrap();
        } else {
            set(&r, &mut s, id, 2.0);
        }
        let before = hash(&s);
        params["stamp"] = shown.value["stamp"].clone();
        assert_eq!(
            call(&r, &mut s, "scatter.fill", params).unwrap_err().error,
            fantasymapcraft_engine::ToolError::BaseChanged,
            "map scale changed: {change_map}"
        );
        assert_eq!(hash(&s), before, "map scale changed: {change_map}");
    }
}
