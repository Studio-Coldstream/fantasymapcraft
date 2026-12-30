//! Own synthetic maps exercise D181 through the production registry.
use super::*;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{Bookkeeping, Payload};

fn scale(r: &Registry, s: &mut Session, value: f64) {
    call(r, s, "map.set_content_scale", json!({"scale": value})).unwrap();
}

#[test]
fn scale_respaces_both_ways_keeps_hand_sizes_and_undoes_exactly() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    scale(&r, &mut s, 12.0);
    let made = call(
        &r,
        &mut s,
        "scatter.fill",
        json!({
            "polygon":[[[-400,-400],[400,-400],[400,400],[-400,400]]],
            "mix":[{"slot":"terrain.mountain"}], "spacing":8,
            "keep_on_land":false,"seed":425,"adapts":false
        }),
    )
    .unwrap();
    let fill = made.value["fill"].as_u64().unwrap();
    let instances = |s: &Session| super::scatter::instances(s, fill);
    let original = instances(&s);
    assert!(original.len() > 5);
    let hand = *original.keys().next().unwrap();
    call(&r, &mut s, "object.transform", json!({"ids":[hand],"scale_by":1.7})).unwrap();
    let resized = instances(&s)[&hand];
    assert!(resized.1.scale > original[&hand].1.scale, "the adapting fill keeps the hand resize immediately");
    let others: Vec<_> = original.keys().copied().filter(|id| *id != hand).take(2).collect();
    let (pin, tombstone) = (others[0], others[1]);
    call(&r, &mut s, "object.transform", json!({"ids":[pin],"flip":"on"})).unwrap();
    call(&r, &mut s, "object.delete", json!({"ids":[tombstone]})).unwrap();
    let pin_before = instances(&s)[&pin];
    let tombstone_before = instances(&s)[&tombstone];
    assert!(tombstone_before.2.tombstone);
    let before = hash(&s);
    scale(&r, &mut s, 24.0);
    assert!(instances(&s).len() < original.len());
    assert_eq!(instances(&s)[&hand], resized, "hand size and identity survive coarsening");
    assert_eq!(instances(&s)[&pin], pin_before);
    assert_eq!(instances(&s)[&tombstone], tombstone_before);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo restores setting and all fill results");
    scale(&r, &mut s, 6.0);
    assert!(instances(&s).len() > original.len());
    assert_eq!(instances(&s)[&hand], resized, "hand size survives refinement");
    assert_eq!(instances(&s)[&pin], pin_before);
    assert_eq!(instances(&s)[&tombstone], tombstone_before);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    for value in [0.0, 0.249, 64.01, -1.0] {
        assert!(call(&r, &mut s, "map.set_content_scale", json!({"scale":value})).is_err());
        assert_eq!(hash(&s), before);
    }
}

#[test]
fn new_maps_store_scale_and_legacy_maps_keep_their_appearance_until_changed() {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, View, Work, build_display_list};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_fonts(super::label::test_fonts())
        .with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    place(&mut s, json!({"item":"castle.1","pack":"world-parchment","x":0,"y":0}));
    call(&r, &mut s, "label.add", json!({"text":"Highwatch","style":"names.default","anchor":{"point":[0,200]}})).unwrap();
    let map = s.map().unwrap();
    assert!(map.settings().content_scale.is_some());
    let mut settings = map.settings().clone();
    (settings.content_scale, settings.symbol_scale) = (None, None);
    let legacy = map.with_settings(settings).unwrap();
    let widths = |map: &fantasymapcraft_doc::Map| {
        let look = s.look().unwrap();
        let cancel = CancelToken::new();
        let built = build_display_list(
            View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
            look,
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
    };
    let old = widths(&legacy);
    let new = widths(map);
    // Symbols larger than a map of before had them, and names smaller: neither is drawn at the size it has of its own.
    assert!(new.0 > old.0 && new.1 < old.1);
    let mut settings = map.settings().clone();
    settings.content_scale = settings.content_scale.map(|s| s / 2.0);
    settings.symbol_scale = settings.symbol_scale.map(|s| s / 2.0);
    let smaller = map.with_settings(settings).unwrap();
    let smaller = widths(&smaller);
    assert!(new.0 > smaller.0 && new.1 > smaller.1);
    let loaded: fantasymapcraft_doc::LoadedMap = serde_json::from_slice(&serde_json::to_vec(&legacy).unwrap()).unwrap();
    let legacy = loaded.into_map(&mut Bookkeeping::default()).unwrap();
    assert_eq!(widths(&legacy), old);
    for kind in ["city", "battle"] {
        let mut other = Session::new();
        call(&r, &mut other, "map.new", json!({"kind":kind})).unwrap();
        assert!(other.map().unwrap().settings().content_scale.is_some());
    }
}

#[test]
fn scale_change_replays_from_the_journal() {
    use fantasymapcraft_testkit::memfs::MemFs;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    scale(&r, &mut s, 12.0);
    call(&r, &mut s, "scatter.fill", json!({"polygon":[[[-200,-200],[200,-200],[200,200],[-200,200]]], "mix":[{"slot":"terrain.mountain"}], "spacing":8,"keep_on_land":false,"seed":425,"adapts":false})).unwrap();
    let fs = MemFs::new();
    s.attach(super::durability::owned(&fs), super::durability::options()).unwrap();
    let before = hash(&s);
    scale(&r, &mut s, 20.0);
    let after = hash(&s);
    assert_ne!(before, after);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(super::durability::owned(&fs), None, super::durability::options()).unwrap();
    assert_eq!(hash(&recovered), after);
}

#[test]
fn mixed_symbol_and_label_sizes_share_one_transform_and_undo_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(super::label::test_fonts());
    let symbol = place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0}));
    let label = call(&r, &mut s, "label.add", json!({"text":"Doom","style":"names.default","anchor":{"point":[0,50]}})).unwrap().value["ids"]["object"]
        .as_u64()
        .unwrap();
    let before = hash(&s);
    call(&r, &mut s, "object.transform", json!({"ids":[symbol,label],"scale_by":1.7})).unwrap();
    for raw in [symbol, label] {
        match s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
            Payload::Instance { xform, .. } => assert!(xform.scale > fantasymapcraft_doc::object::SCALE_ONE),
            Payload::Label(l) => assert!(l.overrides.size_scale.unwrap() > 1.0),
            _ => panic!("wrong payload"),
        }
    }
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

#[test]
fn locked_fills_are_held_and_scale_undo_and_cancellation_are_exact() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    scale(&r, &mut s, 12.0);
    let made = call(&r, &mut s, "scatter.fill", json!({"polygon":[[[-200,-200],[200,-200],[200,200],[-200,200]]],"mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":425,"adapts":false})).unwrap();
    let fill = made.value["fill"].as_u64().unwrap();
    call(&r, &mut s, "object.set_locked", json!({"ids":[fill],"locked":true})).unwrap();
    let before = hash(&s);
    let original = super::scatter::instances(&s, fill);
    let content = s.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).unwrap().content().clone();
    let out = call(&r, &mut s, "map.set_content_scale", json!({"scale":24})).unwrap();
    assert_eq!(out.value["held"], json!([fill]));
    assert!(!out.notices.is_empty());
    assert_eq!(super::scatter::instances(&s, fill), original);
    assert_eq!(s.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).unwrap().content(), &content);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "object.set_locked", json!({"ids":[fill],"locked":false})).unwrap();
    let content = s.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).unwrap().content().clone();
    call(&r, &mut s, "layer.set_locked", json!({"core":"world.terrain","on":true})).unwrap();
    let before = hash(&s);
    let out = call(&r, &mut s, "map.set_content_scale", json!({"scale":24})).unwrap();
    assert_eq!(out.value["held"], json!([fill]));
    assert_eq!(super::scatter::instances(&s, fill), original);
    assert_eq!(s.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).unwrap().content(), &content);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(r.invoke(&mut s, "map.set_content_scale", json!({"scale":24}), &Authority::without_files(Caller::Mcp), &cancel, &NoProgress).is_err());
    assert_eq!(hash(&s), before);
}

fn default_world_session() -> Session {
    Session::new()
        .with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
}

fn default_world() -> Session {
    let mut s = default_world_session();
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"world"})).unwrap();
    s
}

#[test]
fn default_scale_clicks_hit_placed_and_filled_symbols_away_from_their_anchors() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = default_world();
    let placed = place(&mut s, json!({"item":"castle.1","pack":"world-parchment","x":500,"y":500}));
    let made = call(
        &r,
        &mut s,
        "scatter.fill",
        json!({
            "polygon":[[[-900,-900],[-100,-900],[-100,-100],[-900,-100]]],
            "mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":425,"adapts":true
        }),
    )
    .unwrap();
    let fill = made.value["fill"].as_u64().unwrap();
    let filled = super::scatter::instances(&s, fill);
    assert!(!filled.is_empty());
    let (&id, (_, xform, _)) = filled.iter().next().unwrap();
    // Its box is four map units wide at most before the map's symbol scale.
    let out_by = s.map().unwrap().settings().symbol_scale();
    for (id, x, y) in [(placed, 500.0, 500.0), (id, xform.x as f64 / 1024.0, xform.y as f64 / 1024.0)] {
        let out = call(&r, &mut s, "object.at", json!({"x":x+out_by,"y":y-out_by,"tolerance_mu":0})).unwrap();
        assert!(out.value["objects"].as_array().unwrap().iter().any(|o| o["id"] == id));
    }
}

#[test]
fn default_scale_box_and_lasso_use_the_whole_scaled_symbol() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = default_world();
    let inside = place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0}));
    let beside = place(&mut s, json!({"slot":"terrain.mountain","x":400,"y":0}));
    for params in [json!({"box":[-130,-250,130,30]}), json!({"ring":[[-130,-250],[130,-250],[130,30],[-130,30]]})] {
        let out = call(&r, &mut s, "object.within", params).unwrap();
        let ids: Vec<_> = out.value["objects"].as_array().unwrap().iter().map(|o| o["id"].as_u64().unwrap()).collect();
        assert!(ids.contains(&inside));
        assert!(!ids.contains(&beside));
    }
    // Both shapes enclose the unscaled symbol but cut through the default-scale drawing.
    for params in [json!({"box":[-10,-10,10,10]}), json!({"ring":[[-10,-10],[10,-10],[10,10],[-10,10]]})] {
        let out = call(&r, &mut s, "object.within", params).unwrap();
        assert!(!out.value["objects"].as_array().unwrap().iter().any(|o| o["id"] == inside));
    }
}

#[test]
fn label_size_factors_are_checked_and_drawing_notices_reach_the_caller() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = default_world().with_fonts(super::label::test_fonts());
    let label = call(&r, &mut s, "label.add", json!({"text":"Doom","style":"names.default","anchor":{"point":[0,0]},"overrides":{"letter_spacing":4.0}}))
        .unwrap()
        .value["ids"]["object"]
        .as_u64()
        .unwrap();
    let before = hash(&s);
    for value in [0.0, -1.0, 5000.0] {
        let err = call(&r, &mut s, "object.transform", json!({"ids":[label],"scale_by":value})).unwrap_err();
        assert!(format!("{err:?}").contains("scale_by"));
        assert_eq!(hash(&s), before);
    }
    let out = call(&r, &mut s, "object.transform", json!({"ids":[label],"scale_to":16})).unwrap();
    let reset = call(&r, &mut s, "label.edit", json!({"id":label,"text":"Doom"})).unwrap();
    assert_eq!(out.notices, reset.notices, "size transforms report the same drawing warnings as label edits");
    assert!(out.notices.iter().any(|n| n.english().contains("more simply")), "labels report letter spacing held to layout limits: {:?}", out.notices);
}

#[test]
fn default_scale_adapting_fill_respaces_both_ways_and_keeps_a_hand_size() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = default_world();
    let made = call(
        &r,
        &mut s,
        "scatter.fill",
        json!({
            "polygon":[[[-900,-900],[900,-900],[900,900],[-900,900]]],
            "mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":425,"adapts":true
        }),
    )
    .unwrap();
    let fill = made.value["fill"].as_u64().unwrap();
    let original = super::scatter::instances(&s, fill);
    assert!(original.len() > 5);
    let hand = *original.keys().next().unwrap();
    call(&r, &mut s, "object.transform", json!({"ids":[hand],"scale_by":1.7})).unwrap();
    let resized = super::scatter::instances(&s, fill)[&hand];
    scale(&r, &mut s, 20.0);
    let fine = super::scatter::instances(&s, fill);
    assert!(fine.len() > original.len(), "halving the default scale creates more symbols");
    assert_eq!(fine[&hand].1.scale, resized.1.scale);
    assert_eq!(fine[&hand].2, resized.2);
    scale(&r, &mut s, 40.0);
    let coarse = super::scatter::instances(&s, fill);
    assert!(coarse.len() < fine.len(), "doubling the scale removes generic symbols");
    assert_eq!(coarse[&hand].1.scale, resized.1.scale);
    assert_eq!(coarse[&hand].2, resized.2);
    scale(&r, &mut s, 20.0);
    let finer = super::scatter::instances(&s, fill);
    assert!(finer.len() > coarse.len());
    assert_eq!(finer[&hand].1.scale, resized.1.scale);
    assert_eq!(finer[&hand].2, resized.2);
}

/// Drawn widths of the one placed symbol and the one name in `s` (its fonts its look's).
fn drawn_widths(s: &Session) -> (f64, i64) {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, View, Work, build_display_list};
    let map = s.map().unwrap();
    let look = s.look().unwrap();
    let cancel = CancelToken::new();
    let built = build_display_list(
        View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
        look,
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

/// D217: the symbol scale moves symbols alone, the map scale moves both, each in one undo step;
/// the legacy command afterwards still means symbols ×S and names ×S/24.
#[test]
fn symbol_scale_leaves_names_alone_and_map_scale_moves_both() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = default_world().with_fonts(super::label::test_fonts());
    place(&mut s, json!({"item":"castle.1","pack":"world-parchment","x":0,"y":0}));
    call(&r, &mut s, "label.add", json!({"text":"Highwatch","style":"names.default","anchor":{"point":[0,200]}})).unwrap();
    let (symbol0, name0) = drawn_widths(&s);
    assert!(symbol0 > 0.0 && name0 > 0);
    let before = hash(&s);
    // Neither number, and numbers past their range, refuse before anything changes.
    for params in [json!({}), json!({"map_scale":0}), json!({"symbol_scale":256.01}), json!({"map_scale":2,"symbol_scale":-1})] {
        assert!(call(&r, &mut s, "map.set_scale", params).is_err());
        assert_eq!(hash(&s), before);
    }
    let out = call(&r, &mut s, "map.set_scale", json!({"symbol_scale":10})).unwrap();
    assert_eq!(out.value["changed"], true);
    let (symbol1, name1) = drawn_widths(&s);
    assert!(symbol1 < symbol0, "the symbol scale shrinks symbols");
    assert_eq!(name1, name0, "and leaves names alone");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo step");
    call(&r, &mut s, "map.set_scale", json!({"map_scale":2})).unwrap();
    let (symbol2, name2) = drawn_widths(&s);
    assert!(symbol2 > symbol0 && name2 > name0, "the map scale moves both");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    // The legacy command keeps its present meaning over the two numbers: S alone.
    scale(&r, &mut s, 40.0);
    let both = drawn_widths(&s);
    assert!(both.0 > symbol0 && both.1 > name0, "a new map's own two are smaller");
    call(&r, &mut s, "map.set_scale", json!({"map_scale":2,"symbol_scale":10})).unwrap();
    assert_ne!(drawn_widths(&s), both);
    scale(&r, &mut s, 40.0);
    assert_eq!(drawn_widths(&s), both, "back at the drawing the two numbers replaced");
    let described = call(&r, &mut s, "map.describe", json!({})).unwrap();
    assert_eq!(described.value["map_scale"], 1.0);
    assert!(described.value["symbol_scale"].as_f64().unwrap() > 1.0);
}

/// D217: a new map's two numbers reach the map and its description; at defaults every kind
/// reads map scale 1, and a World map the extent's symbol scale, as a D181 new map drew.
#[test]
fn new_map_scales_reach_the_map_at_defaults_and_when_chosen() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let defaults = |kind: &str, half: Option<u32>| {
        let mut s = Session::new();
        let mut params = json!({"kind":kind});
        if let Some(half) = half {
            params["half_extent_mu"] = half.into();
        }
        call(&r, &mut s, "map.new", params).unwrap();
        call(&r, &mut s, "map.describe", json!({})).unwrap().value
    };
    let wide = defaults("world", None);
    assert_eq!(wide["map_scale"], 1.0);
    assert!(wide["symbol_scale"].as_f64().unwrap() > 1.0, "the default extent's symbol scale");
    assert_eq!(wide["legacy_scale"], false);
    let narrow = defaults("world", Some(512));
    assert!(narrow["symbol_scale"].as_f64().unwrap() < wide["symbol_scale"].as_f64().unwrap(), "a smaller extent starts smaller");
    // A Battle map sizes its props in cells (R7 B5): the same symbol scale at every extent, as a City map's.
    let (battle, small_battle) = (defaults("battle", None), defaults("battle", Some(512)));
    assert_eq!(battle["map_scale"], wide["map_scale"]);
    assert_eq!(battle["symbol_scale"], small_battle["symbol_scale"], "a battle map's props do not follow its extent");
    // A City map draws houses to its size, where a World map's signs stand for whole towns.
    let city = defaults("city", None);
    assert_eq!(city["map_scale"], wide["map_scale"]);
    assert!(city["symbol_scale"].as_f64().unwrap() < wide["symbol_scale"].as_f64().unwrap(), "houses, not signs");
    // A larger City map holds more town, not larger houses: its metre and its houses are the same.
    let metre = |s: &Session| s.map().unwrap().settings().distance.as_ref().map(|d| (d.unit.clone(), d.per_mu));
    let (mut usual, mut huge) = (Session::new(), Session::new());
    call(&r, &mut usual, "map.new", json!({"kind":"city"})).unwrap();
    let made = call(&r, &mut huge, "map.new", json!({"kind":"city","half_extent_mu":100_000})).unwrap();
    assert_eq!(made.value["symbol_scale"], city["symbol_scale"]);
    assert!(!made.notices.iter().any(|n| n.english().contains("was held")), "{:?}", made.notices);
    assert!(metre(&usual).is_some_and(|d| d.0 == "m") && metre(&usual) == metre(&huge));
    let mut s = Session::new();
    let made = call(&r, &mut s, "map.new", json!({"kind":"world","map_scale":2,"symbol_scale":10})).unwrap();
    assert_eq!(made.value["map_scale"], 2.0);
    assert_eq!(made.value["symbol_scale"], 10.0);
    let settings = s.map().unwrap().settings();
    assert_eq!((settings.map_scale(), settings.symbol_scale()), (2.0, 10.0));
    assert_eq!(settings.symbol_product(), 20.0);
    assert_eq!(settings.name_scale(), 2.0 * (settings.content_scale.unwrap() / 24.0), "names take the map scale over the anchor's calibration");
}

/// #789: every shape is as long as the square map and no higher than it, with the same scales, and
/// takes generated land inside it, paper and a frame; an unknown shape is refused.
#[test]
fn a_new_map_takes_a_standard_shape() {
    use fantasymapcraft_engine::tools::map::Shape;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut heights = Vec::new();
    for shape in Shape::ALL {
        let mut s = default_world_session();
        let made = call(&r, &mut s, "map.new", json!({"kind":"world","seed":7,"shape":shape})).unwrap().value;
        let extent = s.map().unwrap().meta().extent;
        let (w, h) = (extent.max().x - extent.min().x, extent.max().y - extent.min().y);
        let mut square = Session::new();
        let plain = call(&r, &mut square, "map.new", json!({"kind":"world","seed":7})).unwrap().value;
        let of = square.map().unwrap().meta().extent;
        assert!(w == of.max().x - of.min().x && h <= w && (h == w) == (shape == Shape::Square), "{shape:?}: {w} {h}");
        assert_eq!((&made["map_scale"], &made["symbol_scale"]), (&plain["map_scale"], &plain["symbol_scale"]), "{shape:?}");
        heights.push(h);
        let mut stood = Session::new();
        let upright = call(&r, &mut stood, "map.new", json!({"kind":"world","seed":7,"shape":shape,"upright":true})).unwrap().value;
        let of = stood.map().unwrap().meta().extent;
        assert_eq!((of.max().x - of.min().x, of.max().y - of.min().y), (h, w), "{shape:?} upright");
        assert_eq!((&upright["map_scale"], &upright["symbol_scale"]), (&plain["map_scale"], &plain["symbol_scale"]), "{shape:?} upright");
        call(&r, &mut s, "world.generate", json!({"seed":3,"detail":2})).unwrap();
        call(&r, &mut s, "paper.set", json!({"pack":"basics","preset":"aged"})).unwrap();
        call(&r, &mut s, "finish.frame", json!({})).unwrap();
        let map = s.map().unwrap();
        let land = map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects()).next().unwrap();
        let fantasymapcraft_doc::Payload::Painted { painted, .. } = map.object(*land).unwrap().payload() else { panic!("not land") };
        let bounds = painted.outline.to_region().bounds().unwrap();
        assert!(extent.contains(bounds.min()) && extent.contains(bounds.max()), "{shape:?}");
    }
    heights.sort();
    heights.dedup();
    assert_eq!(heights.len(), Shape::ALL.len(), "each is a shape of its own");
    assert!(call(&r, &mut Session::new(), "map.new", json!({"kind":"world","shape":"round"})).is_err());
}

/// D217: sizes past what drawing checks refuse with the reason and change nothing.
#[test]
fn scales_past_the_drawing_limits_are_refused_with_nothing_changed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = default_world().with_fonts(super::label::test_fonts());
    place(&mut s, json!({"item":"castle.1","pack":"world-parchment","x":0,"y":0}));
    // A name already at its largest own size: the map scale alone takes it past the drawing
    // limit the check reads (checked before staging, so the map scale is refused whole).
    call(&r, &mut s, "label.add", json!({"text":"Highwatch","style":"names.default","anchor":{"point":[0,200]},"overrides":{"size_scale":16}})).unwrap();
    let before = hash(&s);
    let err = call(&r, &mut s, "map.set_scale", json!({"map_scale":64})).unwrap_err();
    assert!(format!("{err:?}").contains("drawing size limits"), "{err:?}");
    assert_eq!(hash(&s), before);
}

/// D217: a journal written with the new command replays to the same map.
#[test]
fn a_two_number_scale_change_replays_from_the_journal() {
    use fantasymapcraft_testkit::memfs::MemFs;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    scale(&r, &mut s, 12.0);
    let fs = MemFs::new();
    s.attach(super::durability::owned(&fs), super::durability::options()).unwrap();
    call(&r, &mut s, "map.set_scale", json!({"map_scale":2,"symbol_scale":8})).unwrap();
    let after = hash(&s);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(super::durability::owned(&fs), None, super::durability::options()).unwrap();
    assert_eq!(hash(&recovered), after);
}

/// D217: a journal whose settings patch carries only D181's anchor (as every journal written
/// before the two numbers does: both new fields absent) replays to the same map.
#[test]
fn an_old_settings_journal_replays() {
    use fantasymapcraft_testkit::memfs::MemFs;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let fs = MemFs::new();
    s.attach(super::durability::owned(&fs), super::durability::options()).unwrap();
    scale(&r, &mut s, 12.0);
    let settings = s.map().unwrap().settings();
    assert!(settings.map_scale.is_none() && settings.symbol_scale.is_none(), "the patch on disk is the old shape");
    let after = hash(&s);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(super::durability::owned(&fs), None, super::durability::options()).unwrap();
    assert_eq!(hash(&recovered), after);
}

/// Every kind of map has room for symbols four times as large as a new one's and more: they are drawn so, a fill's stand apart accordingly,
/// and the map reads back. With the map scale at its most too they would be larger than is drawn, which is refused in words.
#[test]
fn symbols_grow_by_themselves_to_the_symbol_scales_most_on_every_kind_of_map() {
    use fantasymapcraft_doc::{MapKind, MapSettings};
    let r = fantasymapcraft_tools::registry().unwrap();
    for (kind, id, slot) in [(MapKind::World, "world", "terrain.mountain"), (MapKind::City, "city", "town.tree"), (MapKind::Battle, "battle", "prop.crate")] {
        let mut s = Session::new()
            .with_look(fantasymapcraft_tools::packs::host_look(kind).unwrap())
            .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
            .with_fonts(super::label::test_fonts());
        call(&r, &mut s, "map.new", json!({"kind":id})).unwrap();
        let ring = json!([[[-900, -900], [900, -900], [900, 900], [-900, 900]]]);
        let fill = call(&r, &mut s, "scatter.fill", json!({"polygon":ring,"mix":[{"slot":slot}],"keep_on_land":false,"seed":3})).unwrap();
        let fill = fill.value["fill"].as_u64().unwrap();
        let standing = |s: &Session| super::scatter::instances(s, fill).values().filter(|i| !i.2.tombstone).count();
        let usual = s.map().unwrap().settings().symbol_scale();
        let (first, many) = (drawn_widths(&s).0, standing(&s));
        let before = hash(&s);
        let most = MapSettings::SYMBOL_SCALE_MAX;
        assert!(most >= 4.0 * usual, "{id}");
        call(&r, &mut s, "map.set_scale", json!({"symbol_scale":most})).unwrap();
        assert!(standing(&s) > 0 && standing(&s) < many, "{id}: {many}, then {}", standing(&s));
        assert!((drawn_widths(&s).0 / first * usual / most - 1.0).abs() < 1e-6, "{id}");
        let bytes = serde_json::to_vec(s.map().unwrap()).unwrap();
        let loaded: fantasymapcraft_doc::LoadedMap = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(loaded.into_map(&mut Bookkeeping::default()).unwrap().semantic_hash(), s.map().unwrap().semantic_hash(), "{id}");
        let large = hash(&s);
        let refused = format!("{:?}", call(&r, &mut s, "map.set_scale", json!({"map_scale":64})).unwrap_err());
        assert!(refused.contains("drawing size limits"), "{id}: {refused}");
        assert_eq!(hash(&s), large, "{id}");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "{id}");
    }
}

/// A village, a town and a city: the page is narrower the smaller the place is, a house as large in metres on each, and a name as large on
/// the page. A city is the City map there has always been.
#[test]
fn a_city_map_is_as_wide_as_the_place_it_is_of() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let made = |params: serde_json::Value| {
        let mut s = Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_fonts(super::label::test_fonts());
        call(&r, &mut s, "map.new", params).unwrap();
        s
    };
    let wide = |s: &Session| {
        let extent = s.map().unwrap().meta().extent;
        (extent.max().x - extent.min().x) as f64
    };
    let of = |params: serde_json::Value| {
        let mut s = made(params);
        call(&r, &mut s, "symbol.place", json!({"slot":"town.house.medium","x":0,"y":0,"seed":1,"core":"city.buildings"})).unwrap();
        call(&r, &mut s, "label.add", json!({"text":"Highwatch","style":"names.default","anchor":{"point":[0,30]}})).unwrap();
        let (house, name) = drawn_widths(&s);
        (wide(&s), house, name as f64 / wide(&s), s.map().unwrap().settings().distance.clone())
    };
    let [village, town, city] = ["village", "town", "city"].map(|place| of(json!({"kind":"city","settlement":place})));
    assert!(village.0 < town.0 && town.0 < city.0);
    for smaller in [&village, &town] {
        assert_eq!((smaller.1, &smaller.3), (city.1, &city.3), "a house, and a metre, of one size");
        assert!((smaller.2 / city.2 - 1.0).abs() < 0.02, "a name takes {} of the page, a city's {}", smaller.2, city.2);
    }
    // Another width: the names go by it.
    let wider = of(json!({"kind":"city","settlement":"village","half_extent_mu":300}));
    assert!(wider.0 > village.0 && wider.1 == village.1 && (wider.2 / village.2 - 1.0).abs() < 0.02);

    let (said, unsaid) = (made(json!({"kind":"city","settlement":"city"})), made(json!({"kind":"city"})));
    let kept = |s: &Session| (s.map().unwrap().meta().extent, s.map().unwrap().settings().clone());
    assert_eq!(kept(&said), kept(&unsaid));
    // What was asked for without it is as before, too.
    let narrow = of(json!({"kind":"city","half_extent_mu":256}));
    assert!(narrow.0 == village.0 && narrow.2 > village.2);
    let mut none = Session::new();
    assert!(call(&r, &mut none, "map.new", json!({"kind":"world","settlement":"town"})).is_err() && none.map().is_none());
}
