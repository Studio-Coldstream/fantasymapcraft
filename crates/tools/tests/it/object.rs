use super::*;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::{Bookkeeping, LayerTarget};

#[test]
fn object_at_returns_the_topmost_object_under_the_point() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let bottom = square(&mut s);
    let island = fill(&mut s, json!([[[0, 0], [10, 0], [10, 10], [0, 10]], [[2, 2], [2, 4], [4, 4], [4, 2]]]));
    let at = |s: &mut Session, x, y| {
        call(&r, s, "object.at", json!({"x":x,"y":y})).unwrap().value["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(at(&mut s, 1, 1), vec![island, bottom]);
    assert_eq!(at(&mut s, 3, 3), vec![bottom]);
    assert!(at(&mut s, 20, 20).is_empty());
    call(&r, &mut s, "layer.set_visible", json!({"core":"world.land","on":false})).unwrap();
    assert!(at(&mut s, 1, 1).is_empty());
    call(&r, &mut s, "layer.set_visible", json!({"core":"world.land","on":true})).unwrap();
    // A higher core layer wins over the land stack. Move a separately painted object
    // so its nested entry id remains unique.
    let moved = ObjectId::from_raw(square(&mut s)).unwrap();
    let map = s.map().unwrap();
    let content = map.object(moved).unwrap().content().clone();
    let map = map.without_object(moved).unwrap();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let (map, higher) = map.with_new_object(fantasymapcraft_doc::CoreKind::WorldWater, None, content, &mut bk).unwrap();
    s = Session::with_map(map, None).unwrap();
    assert_eq!(at(&mut s, 1, 1), vec![higher.raw(), island, bottom]);
    let detail = call(&r, &mut s, "object.describe", json!({"id":higher.raw()})).unwrap().value;
    let layer = detail["layer"].clone();
    let filtered = call(&r, &mut s, "object.list", json!({"core":"world.water", "layer":layer})).unwrap();
    assert_eq!(filtered.value["objects"].as_array().unwrap(), &vec![detail]);
    let filtered = call(&r, &mut s, "object.at", json!({"x":1,"y":1,"layers":[layer]})).unwrap();
    assert_eq!(filtered.value["objects"].as_array().unwrap().len(), 1);
    // An admitted deletion is visible to queries before it commits.
    let authority = Authority::without_files(Caller::Ui);
    let cancel = CancelToken::new();
    r.admit(
        &mut s,
        "object.delete",
        json!({"ids":[higher.raw()]}),
        &fantasymapcraft_engine::Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress },
    )
    .unwrap();
    assert_eq!(at(&mut s, 1, 1), vec![island, bottom]);
}
#[test]
fn deleting_objects_is_one_undo_step_that_restores_the_semantic_hash() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let a = square(&mut s);
    let b = square(&mut s);
    let before = hash(&s);
    call(&r, &mut s, "object.delete", json!({"ids":[a,b]})).unwrap();
    assert_ne!(hash(&s), before);
    assert!(call(&r, &mut s, "object.list", json!({})).unwrap().value["objects"].as_array().unwrap().is_empty());
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_ne!(hash(&s), before);
}
/// #203: an unattached session writes no format 0, so deleting there is no format-0 write either.
/// Run under `cargo test --release`, this is the release build's path: its encoder
/// refuses while the format is a draft (checked first), and the deletion, its undo and its redo still work.
#[test]
fn an_unattached_session_deletes_in_a_release_build_too() {
    use fantasymapcraft_format::{Build, Patch};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let a = square(&mut s);
    let b = square(&mut s);
    let probe = Patch::ObjectRemove { id: ObjectId::from_raw(a).unwrap() };
    assert_eq!(probe.encode_records(Build::CURRENT, usize::MAX).is_ok(), fantasymapcraft_format::bundle::SAVES, "which build this is");
    let before = hash(&s);
    call(&r, &mut s, "object.delete", json!({"ids":[a,b]})).unwrap();
    assert!(call(&r, &mut s, "object.list", json!({})).unwrap().value["objects"].as_array().unwrap().is_empty());
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_ne!(hash(&s), before);
}
/// D54, D94 (a), R5 V2a: a locked object, or one in a locked layer, refuses deletion, renaming
/// and duplication for every caller; `object.set_locked` unlocks a locked object but is refused
/// inside a locked layer. A refusal changes nothing.
#[test]
fn a_locked_object_or_one_in_a_locked_layer_is_refused_for_every_caller() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let unlocked = square(&mut s);
    let locked = square(&mut s);
    // Symbols, which duplicate when unlocked, so a refusal of them is the lock's.
    let free = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let held = place(&mut s, json!({"slot":"terrain.hill","x":9,"y":5}));
    let mut free_s = s.clone();
    call(&r, &mut free_s, "object.duplicate", json!({"ids":[free,held],"offset":[1,1]})).unwrap();
    for layer in [false, true] {
        let mut map = s.map().unwrap().clone();
        if layer {
            for core in [fantasymapcraft_doc::CoreKind::WorldLand, fantasymapcraft_doc::CoreKind::WorldTerrain] {
                map = map.with_locked(LayerTarget::Core(core), true).unwrap();
            }
        } else {
            for raw in [locked, held] {
                let object = ObjectId::from_raw(raw).unwrap();
                let mut content = map.object(object).unwrap().content().clone();
                content.locked = true;
                map = map.with_object(object, content, &mut Bookkeeping::default()).unwrap();
            }
        }
        for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Agent] {
            let refused = [
                ("object.delete", json!({"ids":[unlocked,locked]})),
                ("object.rename", json!({"id":locked,"name":"Renamed"})),
                ("object.rename", json!({"id":held,"name":"Renamed"})),
                ("object.duplicate", json!({"ids":[free,held],"offset":[1,1]})),
            ];
            for (name, params) in refused {
                let mut s = Session::with_map(map.clone(), None).unwrap();
                let before = hash(&s);
                let e = r.invoke(&mut s, name, params.clone(), &Authority::without_files(caller), &CancelToken::new(), &NoProgress).unwrap_err();
                assert!(e.message().english().contains("locked"), "{name} {params}: {}", e.message().english());
                assert_eq!(hash(&s), before, "{name} {params} was refused but changed the map");
            }
            // The object's own lock never stops unlocking it; a locked layer does.
            let mut s = Session::with_map(map.clone(), None).unwrap();
            let before = hash(&s);
            let unlock = r.invoke(
                &mut s,
                "object.set_locked",
                json!({"ids":[locked,held],"locked":false}),
                &Authority::without_files(caller),
                &CancelToken::new(),
                &NoProgress,
            );
            if layer {
                assert!(unlock.unwrap_err().message().english().contains("locked"));
                assert_eq!(hash(&s), before);
            } else {
                unlock.unwrap();
                let m = s.map().unwrap();
                assert!([locked, held].iter().all(|&raw| !m.object(ObjectId::from_raw(raw).unwrap()).unwrap().locked()));
            }
        }
    }
}

/// E1.5 (R5 V2a): a rename, a lock and a duplicate each commit as one undo step: undo gives the
/// map back exactly, redo the edit.
#[test]
fn renaming_locking_and_duplicating_are_each_one_undo_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let a = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let b = place(&mut s, json!({"slot":"terrain.hill","x":9,"y":5}));
    let count = |s: &Session| s.map().unwrap().objects().len();
    for (name, params) in [
        ("object.rename", json!({"id":a,"name":"Grey Peak"})),
        ("object.set_locked", json!({"ids":[a,b],"locked":true})),
        ("object.set_locked", json!({"ids":[a,b],"locked":false})),
        // The upper one named first: the copies still stack as the originals do.
        ("object.duplicate", json!({"ids":[b,a],"offset":[4,-2]})),
    ] {
        let before = (hash(&s), count(&s));
        call(&r, &mut s, name, params.clone()).unwrap();
        let after = (hash(&s), count(&s));
        assert_ne!(after.0, before.0, "{name} {params} changed nothing");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!((hash(&s), count(&s)), before, "{name} {params}: one undo gives the map back");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!((hash(&s), count(&s)), after, "{name} {params}: redo gives the edit back");
    }
    let m = s.map().unwrap();
    let names: Vec<&str> = m.objects().iter().filter(|o| o.name() == "Grey Peak").map(|o| o.name()).collect();
    assert_eq!(names.len(), 2, "the rename stuck and its copy kept the name");
    // The copies sit on top of their layer, in their originals' order.
    let at = |raw: u64| match m.object(ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
        fantasymapcraft_doc::Payload::Instance { xform, .. } => xform.point(),
        _ => panic!("{raw} is not a symbol"),
    };
    let layer = m.layers().iter().flat_map(|c| &c.nodes).find(|n| n.objects().contains(&ObjectId::from_raw(a).unwrap())).unwrap();
    let top: Vec<u64> = layer.objects().iter().rev().take(4).rev().map(|o| o.raw()).collect();
    assert_eq!(top[..2], [a, b]);
    let by = fantasymapcraft_geom::GridPoint::from_mu(fantasymapcraft_base::units::Mu(4.0), fantasymapcraft_base::units::Mu(-2.0)).unwrap();
    for (copy, of) in [(top[2], a), (top[3], b)] {
        assert_eq!(at(copy), fantasymapcraft_geom::GridPoint::new(at(of).x + by.x, at(of).y + by.y), "the copies stack as their originals: {top:?}");
    }
}

/// The id of the object a duplicate made of `raw`.
fn copy_of(out: &Value, raw: u64) -> u64 {
    let at = out["duplicated"].as_array().unwrap().iter().position(|v| v.as_u64() == Some(raw)).unwrap();
    out["copies"][at].as_u64().unwrap()
}

/// R5 V2a (C9): each copy goes into its original's layer, moved by the offset, with its name; a
/// fill's symbol copies as placed by hand, a road's junctions and a river's ends are not copied
/// (said), a province stays a province of the same realm, and the originals do not change.
#[test]
fn a_duplicate_keeps_its_layer_and_moves_by_the_offset() {
    use fantasymapcraft_doc::{Label, LabelAnchor, LabelOverrides, LineEnd, ObjectContent, Payload, RefId};
    use fantasymapcraft_geom::GridPoint;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    fill(&mut s, json!([[[0, 0], [80, 0], [80, 80], [0, 80]]]));
    let new = |s: &mut Session, name: &str, params: Value| call(&r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let forest = new(&mut s, "scatter.fill", crate::scatter::forest(json!([[[10, 10], [50, 10], [50, 50], [10, 50]]]), 3));
    let tree = *crate::scatter::instances(&s, forest).keys().next().expect("the forest placed trees");
    let peaks = call(&r, &mut s, "layer.add", json!({"core":"world.terrain","name":"Peaks"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":60,"y":60,"layer":peaks}));
    call(&r, &mut s, "object.rename", json!({"id":peak,"name":"Grey Peak"})).unwrap();
    let main = new(&mut s, "route.draw", json!({"class":"road","steps":[[0,20],[70,20]]}));
    let lane = new(&mut s, "route.draw", json!({"class":"road","steps":[[30,40],[30,20.2]],"ends":{"last":{"snap":{}}}}));
    let river = new(&mut s, "river.draw", json!({"steps":[[60,30],[95,30]],"seed":2}));
    let west = new(&mut s, "realm.draw", json!({"name":"West","colour":"realm_1","rings":[[[0,0],[40,0],[40,40],[0,40]]]}));
    let march = new(&mut s, "realm.draw", json!({"name":"March","colour":"realm_2","parent":west,"rings":[[[0,0],[20,0],[20,20],[0,20]]]}));
    // A label along a curve, put in by the document: no command places labels yet.
    let map = s.map().unwrap();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let text = Label {
        text: "The Wolds".into(),
        style: RefId::new("region").unwrap(),
        anchor: LabelAnchor::Curve(vec![
            GridPoint::from_mu(fantasymapcraft_base::units::Mu(5.0), fantasymapcraft_base::units::Mu(5.0)).unwrap(),
            GridPoint::from_mu(fantasymapcraft_base::units::Mu(25.0), fantasymapcraft_base::units::Mu(9.0)).unwrap(),
        ]),
        align: Default::default(),
        overrides: LabelOverrides::default(),
        leader: None,
    };
    let (map, label) =
        map.with_new_object(fantasymapcraft_doc::CoreKind::WorldNames, None, ObjectContent::new("The Wolds", Payload::Label(text)), &mut bk).unwrap();
    let label = label.raw();
    let mut s = Session::with_map(map, None).unwrap();
    let ids = [tree, peak, main, lane, river, march, label];
    let before = s.map().unwrap().clone();
    let out = call(&r, &mut s, "object.duplicate", json!({"ids":ids,"offset":[3,-4]})).unwrap();
    let notices: Vec<String> = out.notices.iter().map(|m| m.english()).collect();
    let out = out.value;
    let after = s.map().unwrap().clone();
    let by = GridPoint::from_mu(fantasymapcraft_base::units::Mu(3.0), fantasymapcraft_base::units::Mu(-4.0)).unwrap();
    let shift = |p: &GridPoint| GridPoint::new(p.x + by.x, p.y + by.y);
    let describe = |s: &mut Session, raw: u64| call(&r, s, "object.describe", json!({"id":raw})).unwrap().value;
    for raw in ids {
        let copy = copy_of(&out, raw);
        assert_ne!(copy, raw);
        let (was, now) = (describe(&mut s, raw), describe(&mut s, copy));
        assert_eq!((&now["layer"], &now["core"], &now["name"]), (&was["layer"], &was["core"], &was["name"]), "the copy of {raw} keeps its layer and name");
        let id = |raw| ObjectId::from_raw(raw).unwrap();
        assert_eq!(after.object(id(raw)).unwrap().content(), before.object(id(raw)).unwrap().content(), "the original {raw} is unchanged");
        let (o, c) = (before.object(id(raw)).unwrap().payload(), after.object(id(copy)).unwrap().payload());
        match (o, c) {
            (Payload::Instance { xform: a, area: from, .. }, Payload::Instance { xform: b, area, placement, .. }) => {
                assert_eq!(b.point(), shift(&a.point()));
                assert_eq!((b.rotation, b.scale, b.flip), (a.rotation, a.scale, a.flip));
                assert!(area.is_none() && *placement == Default::default(), "a copy is placed by hand");
                assert_eq!(from.is_some(), raw == tree);
            }
            (Payload::Line(a), Payload::Line(b)) => {
                assert_eq!(b.steps, a.steps.iter().map(shift).collect::<Vec<_>>());
                assert!(b.junctions.is_empty() && b.ends == [LineEnd::Free; 2], "the copy of {raw} joins nothing");
            }
            (Payload::Realm(a), Payload::Realm(b)) => {
                let (ra, rb) = (a.intent.bounds().unwrap(), b.intent.bounds().unwrap());
                assert_eq!((rb.min(), rb.max()), (shift(&ra.min()), shift(&ra.max())));
                assert_eq!(b.parent, a.parent, "a province's copy is a province of the same realm");
                assert_eq!(a.intent.twice_area(), b.intent.twice_area());
            }
            (Payload::Label(a), Payload::Label(b)) => {
                assert_eq!(b.anchor.points(), a.anchor.points().iter().map(shift).collect::<Vec<_>>().as_slice());
                assert_eq!(b.text, a.text);
            }
            other => panic!("{raw} copied as another kind: {other:?}"),
        }
    }
    // The lane met the main road at a junction, and the river the sea: both are still joined, their copies are not.
    let line = |m: &fantasymapcraft_doc::Map, raw: u64| match m.object(ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
        Payload::Line(l) => l.clone(),
        _ => panic!(),
    };
    assert!(!line(&after, lane).junctions.is_empty() && line(&after, river).ends.iter().any(|e| *e != LineEnd::Free));
    after.check_network().unwrap();
    assert!(notices.iter().any(|n| n.contains(&tree.to_string()) && n.contains("by hand")), "{notices:?}");
    // A province copied with its realm, named first, is a province of the realm's copy.
    let out = call(&r, &mut s, "object.duplicate", json!({"ids":[march, west],"offset":[0,50]})).unwrap().value;
    let parent = |raw: u64| match s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
        Payload::Realm(realm) => realm.parent.map(ObjectId::raw),
        _ => panic!("{raw} is not a realm"),
    };
    assert_eq!(parent(copy_of(&out, march)), Some(copy_of(&out, west)));
    assert_eq!(parent(copy_of(&out, west)), parent(west));
    assert!(notices.iter().any(|n| n.contains(&lane.to_string()) && n.contains(&river.to_string()) && n.contains("joins")), "{notices:?}");
}

/// R5 V2a (C9): painted land and marks, a fill area, a junction and a tombstone are refused by
/// name, alone or in a batch with what copies, before anything is staged.
#[test]
fn duplicating_land_a_fill_or_a_junction_is_refused_by_name() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let land = fill(&mut s, json!([[[0, 0], [80, 0], [80, 80], [0, 80]]]));
    let new = |s: &mut Session, name: &str, params: Value| call(&r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let forest = new(&mut s, "scatter.fill", crate::scatter::forest(json!([[[10, 10], [50, 10], [50, 50], [10, 50]]]), 3));
    let mut trees = crate::scatter::instances(&s, forest).into_keys();
    let (tree, felled) = (trees.next().unwrap(), trees.next().unwrap());
    call(&r, &mut s, "object.delete", json!({"ids":[felled]})).unwrap();
    let main = new(&mut s, "route.draw", json!({"class":"road","steps":[[0,20],[70,20]]}));
    new(&mut s, "route.draw", json!({"class":"road","steps":[[30,40],[30,20.2]],"ends":{"last":{"snap":{}}}}));
    let junction = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Junction(_))).unwrap().id().raw();
    // Marks: the land object made a mark group, as `object.at`'s test does.
    let mut marked = s.map().unwrap().clone();
    let id = ObjectId::from_raw(land).unwrap();
    let mut content = marked.object(id).unwrap().content().clone();
    if let fantasymapcraft_doc::Payload::Painted { kind, .. } = &mut content.payload {
        *kind = fantasymapcraft_doc::PaintedKind::MarkGroup;
    }
    marked = marked.with_object(id, content, &mut Bookkeeping::default()).unwrap();
    for (session, raw, says) in [
        (&s, land, "painted land or water"),
        (&Session::with_map(marked, None).unwrap(), land, "painted marks"),
        (&s, forest, "fill area"),
        (&s, junction, "road junction"),
        (&s, felled, "tombstone"),
    ] {
        for ids in [json!([raw]), json!([tree, main, raw])] {
            let mut s = session.clone();
            let before = hash(&s);
            let e = call(&r, &mut s, "object.duplicate", json!({"ids":ids,"offset":[1,1]})).unwrap_err().message().english();
            assert!(e.contains(&raw.to_string()) && e.contains(says), "{ids}: {e}");
            assert_eq!(hash(&s), before, "a refused duplicate changed the map");
        }
    }
    // A tombstone is never renamed or locked: locked, it would stop its fill's deletion unseen.
    for (name, params) in [("object.rename", json!({"id":felled,"name":"Ghost"})), ("object.set_locked", json!({"ids":[tree, felled],"locked":true}))] {
        let before = hash(&s);
        let e = call(&r, &mut s, name, params.clone()).unwrap_err().message().english();
        assert!(e.contains(&felled.to_string()) && e.contains("tombstone"), "{name} {params}: {e}");
        assert_eq!(hash(&s), before);
    }
    // One locked already (by a file) can still be unlocked, and then its fill deleted.
    let mut locked = s.map().unwrap().clone();
    let id = ObjectId::from_raw(felled).unwrap();
    let mut content = locked.object(id).unwrap().content().clone();
    content.locked = true;
    locked = locked.with_object(id, content, &mut Bookkeeping::default()).unwrap();
    let mut held = Session::with_map(locked, None).unwrap();
    assert!(call(&r, &mut held.clone(), "object.delete", json!({"ids":[forest]})).is_err());
    call(&r, &mut held, "object.set_locked", json!({"ids":[felled],"locked":false})).unwrap();
    call(&r, &mut held, "object.delete", json!({"ids":[forest]})).unwrap();
    // What copies, copies.
    call(&r, &mut s, "object.duplicate", json!({"ids":[tree, main],"offset":[1,1]})).unwrap();
}

#[test]
fn unsupported_mark_geometry_is_reported_instead_of_a_successful_miss() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let raw = square(&mut s);
    let id = ObjectId::from_raw(raw).unwrap();
    let map = s.map().unwrap();
    let mut content = map.object(id).unwrap().content().clone();
    if let fantasymapcraft_doc::Payload::Painted { kind, .. } = &mut content.payload {
        *kind = fantasymapcraft_doc::PaintedKind::MarkGroup;
    }
    let map = map.with_object(id, content, &mut Bookkeeping::default()).unwrap();
    let mut s = Session::with_map(map, None).unwrap();
    // C3 (R5 V2b1): marks are not drawn without brushes, so a point query does not test them; it
    // says so, counting them, rather than failing or missing them silently.
    let out = call(&r, &mut s, "object.at", json!({"x":1,"y":1})).unwrap();
    assert!(out.value["objects"].as_array().unwrap().iter().all(|o| o["id"] != raw), "a mark group is not reported as hit");
    assert_eq!(out.value["skipped_marks"], 1);
    assert!(out.notices.iter().any(|m| m.english().contains("painted marks")), "the skip is said");
    // What it stores says where it is all the same.
    let detail = call(&r, &mut s, "object.describe", json!({"id":raw})).unwrap();
    assert!(detail.value["bounds"].is_object());
}

/// An agent finds where things are by `bounds`: round what a symbol, a name and a title draw, with their place in it and larger
/// when they are drawn larger, and round what a line stores; the same from every query, and none for what is hidden.
#[test]
fn bounds_are_round_what_is_drawn_whatever_the_kind() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(super::label::test_fonts());
    let new = |s: &mut Session, name: &str, params: Value| call(&r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":100,"y":50}));
    let name = new(&mut s, "label.add", json!({"text":"Harrowmere","style":"names.default","anchor":{"point":[-300,200]}}));
    let title = new(&mut s, "finish.title", json!({"text":"The Marches","x":0,"y":-900}));
    let river = new(&mut s, "river.draw", json!({"steps":[[-50,-60],[20,30]]}));
    let bounds = |s: &mut Session, id: u64| call(&r, s, "object.describe", json!({"id":id})).unwrap().value["bounds"].clone();
    let side = |b: &Value, k: &str| b[k].as_f64().unwrap_or_else(|| panic!("no bounds: {b}"));
    let holds = |b: &Value, x: f64, y: f64| side(b, "x0") <= x && x <= side(b, "x1") && side(b, "y0") <= y && y <= side(b, "y1");
    let wide = |b: &Value| side(b, "x1") - side(b, "x0");
    for (id, x, y) in [(peak, 100.0, 45.0), (name, -300.0, 200.0), (title, 0.0, -890.0), (river, 20.0, 30.0)] {
        let b = bounds(&mut s, id);
        assert!(holds(&b, x, y) && wide(&b) > 1.0, "{id}: {b}");
    }
    let listed = call(&r, &mut s, "object.list", json!({})).unwrap().value["objects"].as_array().unwrap().clone();
    assert!(listed.iter().all(|o| o["bounds"] == bounds(&mut s, o["id"].as_u64().unwrap())), "the list says the same");
    let (small, short) = (wide(&bounds(&mut s, peak)), wide(&bounds(&mut s, name)));
    call(&r, &mut s, "object.transform", json!({"ids":[peak, name],"scale_by":2})).unwrap();
    assert!(wide(&bounds(&mut s, peak)) > 1.5 * small && wide(&bounds(&mut s, name)) > 1.5 * short);
    call(&r, &mut s, "layer.set_visible", json!({"core":"world.names","on":false})).unwrap();
    assert!(bounds(&mut s, name).is_null() && !bounds(&mut s, peak).is_null());
}

#[test]
fn grouped_symbols_prioritise_own_transform_without_changing_stacking() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let a = place(&mut s, json!({"slot":"terrain.mountain","x":10,"y":10}));
    let b = place(&mut s, json!({"slot":"terrain.mountain","x":30,"y":10}));
    let c = place(&mut s, json!({"slot":"terrain.mountain","x":50,"y":10}));
    let group = call(&r, &mut s, "layer.group", json!({"ids":[a,b,c],"name":"Mountains"})).unwrap().value;
    let layer = group["groups"][0]["layer"].as_u64().unwrap();
    let listed = |s: &mut Session| {
        call(&r, s, "object.list", json!({"layer":layer})).unwrap().value["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    let generic = listed(&mut s);
    call(&r, &mut s, "object.transform", json!({"ids":[a],"rotate_to":30,"flip":"on"})).unwrap();
    call(&r, &mut s, "object.transform", json!({"ids":[b],"scale_to":2})).unwrap();
    let before = hash(&s);
    let steps = s.history().len();
    let order = listed(&mut s);
    assert!(order.iter().position(|v| *v == a) < order.iter().position(|v| *v == b));
    assert!(order.iter().position(|v| *v == b) < order.iter().position(|v| *v == c));
    assert_eq!(hash(&s), before);
    assert_eq!(s.history().len(), steps);
    call(&r, &mut s, "object.transform", json!({"ids":[a],"rotate_to":0,"flip":"off"})).unwrap();
    call(&r, &mut s, "object.transform", json!({"ids":[b],"scale_to":1})).unwrap();
    assert_eq!(listed(&mut s), generic);
}

/// R4 K1: a copy keeps its original's style overrides, whether made by Ctrl D or a paste (both
/// `object.duplicate`, the paste at a growing offset) or made of a copy; the original is unchanged.
#[test]
fn a_duplicate_or_a_paste_keeps_the_style_overrides() {
    use fantasymapcraft_doc::{ObjectContent, RefId, StyleOverrides};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":20,"y":20}));
    // No command restyles yet (SC5): the document sets it.
    let style = StyleOverrides::default().with_colour(RefId::new("ink").unwrap(), [150, 30, 30, 255]).unwrap();
    let map = s.map().unwrap();
    let id = ObjectId::from_raw(peak).unwrap();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let map = map.with_object(id, ObjectContent { style: style.clone(), ..map.object(id).unwrap().content().clone() }, &mut bk).unwrap();
    let packs: Vec<_> = s.packs().iter().map(|p| p.as_ref().clone()).collect();
    let mut s = Session::with_map(map, s.look().cloned()).unwrap().with_packs(packs);
    let style_of = |s: &Session, raw: u64| s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap().content().style.clone();
    let mut of = peak;
    for offset in [[2, 2], [4, 4]] {
        let out = call(&r, &mut s, "object.duplicate", json!({"ids":[of],"offset":offset})).unwrap().value;
        let copy = copy_of(&out, of);
        assert_eq!(style_of(&s, copy), style, "the copy of {of} at {offset:?} keeps its style");
        of = copy;
    }
    assert_eq!(style_of(&s, peak), style, "the original is unchanged");
}

/// Where the memory a session has left does not hold the drawing, an object's bounds are said to be unknown and why, which is
/// not what is said of one that is not drawn; what needs no drawing is still told.
#[test]
fn bounds_past_the_sessions_memory_are_unknown_not_none() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session().with_fonts(super::label::test_fonts());
    let river = call(&r, &mut s, "river.draw", json!({"steps":[[-50,-60],[20,30]]})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let name = |s: &mut Session, y: i64| call(&r, s, "label.add", json!({"text":"Mere","style":"names.default","anchor":{"point":[0,y]}})).unwrap();
    let named = name(&mut s, 200).value["ids"]["object"].as_u64().unwrap();
    s.measure_memory();
    let held = s.memory().held();
    let limits = |free: u64| fantasymapcraft_engine::MemoryLimits { budget: held + free, history_cap: held, ..Default::default() };
    // None for any list; and for one of a few points, which a name passes.
    for free in [1 << 19, (1 << 20) + (10 << 10)] {
        let mut tight = s.clone().with_memory_limits(limits(free)).unwrap();
        let listed = call(&r, &mut tight, "object.list", json!({})).unwrap();
        let one = |id: u64| listed.value["objects"].as_array().unwrap().iter().find(|o| o["id"] == id).unwrap();
        assert!(one(named)["bounds"].is_null() && one(named)["bounds_unknown"].as_str().unwrap().contains("memory"), "{}", one(named));
        assert!(one(river)["bounds"].is_object() && one(river)["bounds_unknown"].is_null());
        assert!(listed.notices.iter().any(|n| n.english().contains("could not be worked out")), "and it is said");
    }
    let mut roomy = s.with_memory_limits(limits(1 << 30)).unwrap();
    call(&r, &mut roomy, "layer.set_visible", json!({"core":"world.names","on":false})).unwrap();
    let hidden = call(&r, &mut roomy, "object.describe", json!({"id":named})).unwrap().value;
    assert!(hidden["bounds"].is_null() && hidden["bounds_unknown"].is_null(), "{hidden}");
}
