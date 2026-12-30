//! Rigid selection moves, with generated geometry and existing edit/journal paths.
use super::*;
use fantasymapcraft_base::{Explain, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{Bookkeeping, Payload};

fn point(s: &Session, raw: u64) -> fantasymapcraft_geom::GridPoint {
    let o = s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap();
    match o.payload() {
        Payload::Instance { xform, .. } => xform.point(),
        Payload::Line(l) => l.steps[0],
        Payload::Label(l) => l.anchor.points()[0],
        Payload::FillArea(f) => f.shape.bounds().unwrap().min(),
        _ => panic!("expected movable geometry"),
    }
}

#[test]
fn a_selection_move_carries_fill_symbols_and_undo_restores_the_exact_hash() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let symbol = place(&mut s, json!({"slot":"terrain.mountain","x":10,"y":10}));
    let route = call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[0,0],[10,10],[30,10]]})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let label = call(&r, &mut s, "label.add", json!({"text":"Here","style":"names.default","anchor":{"point":[20,20]}})).unwrap().value["ids"]["object"]
        .as_u64()
        .unwrap();
    let mut params = crate::scatter::forest(json!([crate::scatter::rect(0.0, 0.0, 40.0, 40.0)]), 9);
    params["keep_on_land"] = json!(false);
    let fill = call(&r, &mut s, "scatter.fill", params).unwrap().value["fill"].as_u64().unwrap();
    call(&r, &mut s, "scatter.adapt", json!({"fills":[fill],"on":true})).unwrap();
    let initial = crate::scatter::instances(&s, fill);
    let child = *initial.keys().next().unwrap();
    let deleted = *initial.keys().nth(1).unwrap();
    call(&r, &mut s, "object.delete", json!({"ids":[deleted]})).unwrap();
    call(&r, &mut s, "object.move", json!({"ids":[child],"offset":[1,2]})).unwrap();
    let child_after = crate::scatter::instances(&s, fill)[&child];
    assert!(child_after.2.moved);
    assert!(child_after.1.y > initial[&child].1.y);
    call(&r, &mut s, "object.transform", json!({"ids":[child],"flip":"toggle"})).unwrap();
    let children = crate::scatter::instances(&s, fill);
    assert!(!children.is_empty());
    let ids = [symbol, route, label, fill];
    let points: Vec<_> = ids.iter().map(|&id| point(&s, id)).collect();
    let before = hash(&s);
    call(&r, &mut s, "object.move", json!({"ids":ids,"offset":[5,7]})).unwrap();
    for (&id, old) in ids.iter().zip(points) {
        let at = point(&s, id);
        assert_eq!((at.x - old.x, at.y - old.y), (5 * QUANTA_PER_MU, 7 * QUANTA_PER_MU));
    }
    let after = crate::scatter::instances(&s, fill);
    assert_eq!(after.len(), children.len(), "no re-scatter on the world lattice");
    // The same by a number each way, and not both.
    let moved = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert!(call(&r, &mut s, "object.move", json!({"ids":ids,"offset":[5,7],"dx":5})).is_err());
    call(&r, &mut s, "object.move", json!({"ids":ids,"dx":5,"dy":7})).unwrap();
    assert_eq!(hash(&s), moved);
    for (id, (slot, x, placement)) in children {
        let (new_slot, to, edits) = after[&id];
        assert_eq!(slot, new_slot);
        assert_eq!((to.x - x.x, to.y - x.y), (5 * QUANTA_PER_MU, 7 * QUANTA_PER_MU));
        assert_eq!(edits.pinned, placement.pinned);
        assert_eq!(edits.tombstone, placement.tombstone);
    }
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

#[test]
fn refused_moves_change_nothing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    square(&mut s);
    let frame = call(&r, &mut s, "finish.frame", json!({"style":"checked","inset":4})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let symbol = place(&mut s, json!({"slot":"terrain.mountain","x":10,"y":0}));
    for params in [json!({"ids":[symbol,frame],"offset":[1,2]}), json!({"ids":[symbol],"offset":[1_000_000,0]})] {
        let before = hash(&s);
        assert!(call(&r, &mut s, "object.move", params).is_err());
        assert_eq!(hash(&s), before);
    }
    call(&r, &mut s, "object.set_locked", json!({"ids":[symbol],"locked":true})).unwrap();
    let before = hash(&s);
    let refusal = call(&r, &mut s, "object.move", json!({"ids":[symbol],"offset":[1,2]})).unwrap_err();
    assert!(refusal.message().english().contains("locked"));
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "object.set_locked", json!({"ids":[symbol],"locked":false})).unwrap();
    call(&r, &mut s, "layer.set_locked", json!({"core":"world.terrain","on":true})).unwrap();
    let before = hash(&s);
    assert!(call(&r, &mut s, "object.move", json!({"ids":[symbol],"offset":[1,2]})).is_err());
    assert_eq!(hash(&s), before);
}

mod durability {
    use super::*;
    #[test]
    fn a_move_survives_journal_replay() {
        let r = fantasymapcraft_tools::registry().unwrap();
        let mut s = symbol_session();
        let id = place(&mut s, json!({"slot":"terrain.mountain","x":10,"y":10}));
        let fs = fantasymapcraft_testkit::memfs::MemFs::new();
        s.attach(crate::durability::owned(&fs), crate::durability::options()).unwrap();
        let before = hash(&s);
        call(&r, &mut s, "object.move", json!({"ids":[id],"offset":[5,7]})).unwrap();
        let moved = hash(&s);
        assert_ne!(before, moved);
        drop(s);
        fs.reboot();
        let (recovered, _) = Session::recover(crate::durability::owned(&fs), None, crate::durability::options()).unwrap();
        assert_eq!(hash(&recovered), moved);
    }
}

#[test]
fn joined_ends_move_together_and_refuse_either_line_alone() {
    use fantasymapcraft_doc::LineEnd;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let main = call(&r, &mut s, "river.draw", json!({"steps":[[0,0],[40,0]],"seed":2})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let side = call(&r, &mut s, "river.draw", json!({"steps":[[20,30],[20,0]],"seed":3})).unwrap().value["ids"]["object"].as_u64().unwrap();
    call(&r, &mut s, "river.edit", json!({"id":side,"ends":{"last":{"joins":main}}})).unwrap();
    for (one, other) in [(main, side), (side, main)] {
        let before = hash(&s);
        let error = call(&r, &mut s, "object.move", json!({"ids":[one],"offset":[5,7]})).unwrap_err().message().english();
        assert!(error.contains(&other.to_string()) && error.contains("select both"), "{error}");
        assert_eq!(hash(&s), before);
    }
    let before = [point(&s, main), point(&s, side)];
    call(&r, &mut s, "object.move", json!({"ids":[main,side],"offset":[5,7]})).unwrap();
    for (id, old) in [main, side].into_iter().zip(before) {
        assert_eq!(point(&s, id), fantasymapcraft_geom::GridPoint::new(old.x + 5 * QUANTA_PER_MU, old.y + 7 * QUANTA_PER_MU));
    }
    let Payload::Line(line) = s.map().unwrap().object(ObjectId::from_raw(side).unwrap()).unwrap().payload() else { panic!() };
    assert_eq!(line.ends[1], LineEnd::Joins(ObjectId::from_raw(main).unwrap()));
}

#[test]
fn realms_rivers_decorations_and_curve_labels_translate_without_reshaping() {
    use fantasymapcraft_doc::finish::ScaleBar;
    use fantasymapcraft_doc::{CoreKind, Decoration, ObjectContent, RefId};
    use fantasymapcraft_geom::GridPoint;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let mut ids = Vec::new();
    for (cmd, params) in [
        ("river.draw", json!({"steps":[[0,0],[20,10],[40,0]],"seed":2})),
        ("realm.draw", json!({"name":"West","colour":"realm_1","rings":[[[0,0],[40,0],[40,40],[0,40]],[[10,10],[10,20],[20,20],[20,10]]]})),
        ("label.add", json!({"text":"The hills","style":"names.default","anchor":{"curve":[[0,0],[20,10],[40,0]]}})),
    ] {
        ids.push(call(&r, &mut s, cmd, params).unwrap().value["ids"]["object"].as_u64().unwrap());
    }
    let mut map = s.map().unwrap().clone();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let bar = Decoration::ScaleBar(ScaleBar { at: GridPoint::new(0, 0), length_mu: 100.0, divisions: 4, style: RefId::new("bar.plain").unwrap() });
    let (next, id) = map.with_new_object(CoreKind::WorldFinish, None, ObjectContent::new("", Payload::Decoration(bar)), &mut bk).unwrap();
    map = next;
    ids.push(id.raw());
    let mut s = Session::with_map(map.clone(), None).unwrap();
    let offset = [5, 7];
    let shift = |p: &GridPoint| GridPoint::new(p.x + offset[0] * QUANTA_PER_MU, p.y + offset[1] * QUANTA_PER_MU);
    call(&r, &mut s, "object.move", json!({"ids":ids,"offset":offset})).unwrap();
    for raw in ids {
        let id = ObjectId::from_raw(raw).unwrap();
        let old = map.object(id).unwrap().payload();
        let now = s.map().unwrap().object(id).unwrap().payload();
        match (old, now) {
            (Payload::Line(a), Payload::Line(b)) => {
                assert_eq!(b.steps, a.steps.iter().map(shift).collect::<Vec<_>>());
                let derive = |line: &fantasymapcraft_doc::Line| {
                    let fantasymapcraft_doc::LineShape::River { preset, mouth, recipe_version } = &line.shape else { panic!() };
                    fantasymapcraft_lines::river(
                        &line.steps,
                        fantasymapcraft_derive::build::river_mouth(*mouth),
                        &fantasymapcraft_derive::build::river_preset(preset, line.seed, *recipe_version),
                        &map.meta().limits,
                        &fantasymapcraft_tools::line::budget(),
                    )
                    .unwrap()
                };
                let (a, b) = (derive(a), derive(b));
                assert_eq!(b.centreline, a.centreline.iter().map(shift).collect::<Vec<_>>());
                assert_eq!(b.outline.rings().count(), a.outline.rings().count());
                for (a, b) in a.outline.rings().zip(b.outline.rings()) {
                    assert_eq!(b.points(), a.points().iter().map(shift).collect::<Vec<_>>());
                }
            }
            (Payload::Realm(a), Payload::Realm(b)) => {
                assert_eq!(a.intent.twice_area(), b.intent.twice_area());
                for (a, b) in a.intent.rings().zip(b.intent.rings()) {
                    assert_eq!(b.points(), a.points().iter().map(shift).collect::<Vec<_>>());
                }
                assert_eq!(a.intent.rings().count(), b.intent.rings().count());
            }
            (Payload::Label(a), Payload::Label(b)) => assert_eq!(b.anchor.points(), a.anchor.points().iter().map(shift).collect::<Vec<_>>()),
            (Payload::Decoration(Decoration::ScaleBar(a)), Payload::Decoration(Decoration::ScaleBar(b))) => assert_eq!(b.at, shift(&a.at)),
            _ => panic!("payload changed kind"),
        }
    }
}

#[test]
fn a_sub_grid_move_commits_nothing_and_has_no_notice() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let id = place(&mut s, json!({"slot":"terrain.mountain","x":10,"y":10}));
    let fs = fantasymapcraft_testkit::memfs::MemFs::new();
    s.attach(crate::durability::owned(&fs), crate::durability::options()).unwrap();
    let before = hash(&s);
    let undos = s.history().undo_steps().count();
    let out = call(&r, &mut s, "object.move", json!({"ids":[id],"offset":[0.00001,0.00001]})).unwrap();
    assert_eq!(out.value["changed"], false);
    assert!(out.notices.is_empty());
    assert_eq!(hash(&s), before);
    assert_eq!(s.history().undo_steps().count(), undos);
}

#[test]
fn a_lake_join_or_missing_target_does_not_block_a_river_move() {
    use fantasymapcraft_doc::{CoreKind, LineEnd};
    use fantasymapcraft_geom::GridPoint;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    fill(&mut s, json!([[[-200, -200], [200, -200], [200, 200], [-200, 200]]]));
    let small = ObjectId::from_raw(fill(&mut s, json!([[[60, 60], [90, 60], [90, 90], [60, 90]]]))).unwrap();
    let map = s.map().unwrap();
    let content = map.object(small).unwrap().content().clone();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let (map, lake) = map.without_object(small).unwrap().with_new_object(CoreKind::WorldWater, None, content, &mut bk).unwrap();
    let mut s = Session::with_map(map, None).unwrap().with_look(fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap());
    let river = call(&r, &mut s, "river.draw", json!({"steps":[[10,10],[40,40],[75,75]],"seed":2})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let river_id = ObjectId::from_raw(river).unwrap();
    let Payload::Line(original) = s.map().unwrap().object(river_id).unwrap().payload().clone() else { panic!() };
    assert_eq!(original.ends[1], LineEnd::Joins(lake), "the river auto-joins painted water");
    let other = call(&r, &mut s, "route.draw", json!({"steps":[[-50,0],[-20,0]],"class":"road"})).unwrap().value["ids"]["object"].as_u64().unwrap();
    // Move by itself and in a mixed selection, then repeat with the dangling join.
    for missing in [false, true] {
        if missing {
            let map = s.map().unwrap().without_object(lake).unwrap();
            s = Session::with_map(map, None).unwrap().with_look(fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap());
        }
        for ids in [vec![river], vec![river, other]] {
            let before = hash(&s);
            let out = call(&r, &mut s, "object.move", json!({"ids":ids,"offset":[-100,0]})).unwrap();
            assert_eq!(out.value["changed"], true);
            let Payload::Line(moved) = s.map().unwrap().object(river_id).unwrap().payload() else { panic!() };
            assert_eq!(moved.ends, original.ends, "geometry resolves the preserved join");
            assert_eq!(moved.steps, original.steps.iter().map(|p| GridPoint::new(p.x - 100 * QUANTA_PER_MU, p.y)).collect::<Vec<_>>());
            let preview = call(&r, &mut s, "render.preview", json!({"area":{"x0":-200,"y0":-200,"x1":200,"y1":200},"max_side":128})).unwrap();
            assert!(preview.image.is_some(), "the translated river and lake derive and render");
            call(&r, &mut s, "history.undo", json!({})).unwrap();
            assert_eq!(hash(&s), before);
        }
    }
}

/// How far to move has one name in `object.move` and another in `object.transform`: each takes both, and not both at once.
#[test]
fn how_far_to_move_is_taken_by_either_name() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let start = hash(&s);
    for tool in ["object.move", "object.transform"] {
        call(&r, &mut s, tool, json!({"ids":[peak],"offset":[3,4]})).unwrap();
        assert_ne!(hash(&s), start);
        call(&r, &mut s, tool, json!({"ids":[peak],"move_by":[-3,-4]})).unwrap();
        assert_eq!(hash(&s), start, "{tool}");
        assert!(call(&r, &mut s, tool, json!({"ids":[peak],"move_by":[1,1],"offset":[1,1]})).is_err());
        assert!(call(&r, &mut s, tool, json!({"ids":[peak]})).is_err());
    }
}
