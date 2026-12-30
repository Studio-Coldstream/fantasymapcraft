//! Rubbing out symbols along a stroke (`object.erase`).
use super::*;
use fantasymapcraft_base::Explain;
use fantasymapcraft_doc::{CoreKind, Payload};
use std::collections::BTreeSet;

fn r() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

/// The symbols that stand, by id, with their feet in map units; a fill's emptied places are none.
fn standing(s: &Session) -> Vec<(u64, [f64; 2])> {
    let map = s.map().unwrap();
    let foot = |o: &fantasymapcraft_doc::Object| match o.payload() {
        Payload::Instance { xform, placement, .. } if !placement.tombstone => {
            let (x, y) = xform.point().to_mu();
            Some((o.id().raw(), [x.0, y.0]))
        }
        _ => None,
    };
    map.objects().iter().filter_map(|o| foot(o)).collect()
}

fn ids(s: &Session) -> BTreeSet<u64> {
    standing(s).into_iter().map(|(id, _)| id).collect()
}

fn erase(s: &mut Session, p: Value) -> Value {
    call(&r(), s, "object.erase", p.clone()).unwrap_or_else(|e| panic!("{p}: {}", e.message().english())).value
}

/// A settlement is taken from Places, where it is put when no layer is named, without naming one here either; beside mountains the
/// layer is theirs, as for new terrain.
#[test]
fn a_settlement_is_found_where_it_was_put() {
    let mut s = symbol_session();
    let town = place(&mut s, json!({"slot":"settlement.town","x":0,"y":0}));
    let hill = place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0}));
    let both = erase(&mut s, json!({"path":[[0, 0]],"radius":60,"slots":["settlement.town", "terrain.mountain"]}));
    assert_eq!((&both["count"], ids(&s)), (&json!(1), BTreeSet::from([town])), "{hill} alone: {both}");
    let told = erase(&mut s, json!({"path":[[0, 0]],"radius":60,"slots":["settlement.town"]}));
    assert_eq!((&told["count"], ids(&s)), (&json!(1), BTreeSet::new()), "{told}");
}

/// Only what stands in the circle, is of a kind named, unlocked, shown and in the layer goes; the preview names exactly that and
/// changes nothing; one undo brings all of it back.
#[test]
fn a_stroke_takes_what_stands_under_it_of_its_kind_and_layer_and_nothing_else() {
    let mut s = symbol_session();
    let put = |s: &mut Session, slot: &str, x: f64| place(s, json!({"slot":slot,"x":x,"y":0}));
    let near = put(&mut s, "terrain.mountain", 0.0);
    let far_along = put(&mut s, "terrain.mountain", 80.0);
    let hill = put(&mut s, "terrain.hill", 20.0);
    let locked = put(&mut s, "terrain.mountain", 40.0);
    // Its drawing reaches into the circle, its foot does not.
    let beside = place(&mut s, json!({"slot":"terrain.mountain","x":40,"y":14}));
    call(&r(), &mut s, "object.set_locked", json!({"ids":[locked],"locked":true})).unwrap();
    let upper = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Upper"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let above =
        call(&r(), &mut s, "symbol.place", json!({"slot":"terrain.mountain","x":10,"y":0,"layer":upper})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let lower = s
        .map()
        .unwrap()
        .layer(CoreKind::WorldTerrain)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.objects().contains(&fantasymapcraft_base::ObjectId::from_raw(near).unwrap()))
        .unwrap()
        .id
        .0
        .raw();
    let before = hash(&s);
    let had = ids(&s);

    let stroke = json!({"path":[[-5, 0],[50, 0],[85, 0]],"radius":10,"slots":["terrain.mountain"],"layer":lower});
    let shown = call(&r(), &mut s, "object.erase_preview", stroke.clone()).unwrap().value;
    assert_eq!(hash(&s), before, "a preview changes nothing");
    let told = erase(&mut s, stroke);
    assert_eq!(shown["would_erase"], told["erased"]);
    assert_eq!((&told["locked"], &told["other_kinds"]), (&json!(1), &json!(1)), "{told}");
    let gone: BTreeSet<u64> = had.difference(&ids(&s)).copied().collect();
    assert_eq!(gone, BTreeSet::from([near, far_along]), "hill {hill}, locked {locked}, beside {beside} and {above} in the layer above stay");
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo step");

    // Every kind takes the hill too, and still nothing locked.
    erase(&mut s, json!({"path":[[-5, 0],[85, 0]],"radius":10,"every_kind":true,"layer":lower}));
    assert_eq!(ids(&s), BTreeSet::from([locked, beside, above]));
}

/// A symbol of a fill stays gone when the fill is arranged again, as one deleted by hand does; those of a locked or a hidden fill
/// stay, and nothing goes from a locked or a hidden layer.
#[test]
fn a_fills_symbols_stay_gone_and_what_is_locked_or_hidden_stays() {
    let mut s = symbol_session();
    let area = json!([[[0, 0], [200, 0], [200, 200], [0, 200]]]);
    let wood = json!({"polygon":area,"mix":[{"slot":"terrain.hill"}],"spacing":8,"keep_on_land":false,"seed":4});
    let fill = call(&r(), &mut s, "scatter.fill", wood).unwrap().value["fill"].as_u64().unwrap();
    let stroke = json!({"path":[[100, 0],[100, 200]],"radius":20,"slots":["terrain.hill"]});
    let under = |s: &Session| standing(s).iter().filter(|(_, p)| (p[0] - 100.0).abs() <= 20.0).count();
    let (had, all) = (under(&s), standing(&s).len());
    assert!(had > 3 && all > had);

    for (tool, on, off) in [
        ("object.set_locked", json!({"ids":[fill],"locked":true}), json!({"ids":[fill],"locked":false})),
        ("scatter.update", json!({"fill":fill,"visible":false}), json!({"fill":fill,"visible":true})),
    ] {
        call(&r(), &mut s, tool, on).unwrap();
        assert_eq!(erase(&mut s, stroke.clone())["count"], json!(0), "{tool}");
        call(&r(), &mut s, tool, off).unwrap();
        assert_eq!(standing(&s).len(), all, "{tool}");
    }
    for (tool, on, off) in [
        ("layer.set_locked", json!({"core":"world.terrain","on":true}), json!({"core":"world.terrain","on":false})),
        ("layer.set_visible", json!({"core":"world.terrain","on":false}), json!({"core":"world.terrain","on":true})),
    ] {
        call(&r(), &mut s, tool, on).unwrap();
        assert!(call(&r(), &mut s, "object.erase", stroke.clone()).is_err(), "{tool}");
        call(&r(), &mut s, tool, off).unwrap();
        assert_eq!(standing(&s).len(), all, "{tool}");
    }

    assert_eq!(erase(&mut s, stroke)["count"], json!(had));
    call(&r(), &mut s, "scatter.rederive", json!({"fill":fill})).unwrap();
    assert_eq!((under(&s), standing(&s).len()), (0, all - had), "arranged again, the way stays clear");
}

/// Thousands go, and come back, as one step: more than one `object.delete` names.
#[test]
fn thousands_go_in_one_undo_step() {
    let mut s = symbol_session();
    for (i, at) in [0, 400, 800].into_iter().enumerate() {
        let area = json!([[[at, 0], [at + 380, 0], [at + 380, 380], [at, 380]]]);
        let wood = json!({"polygon":area,"mix":[{"slot":"terrain.hill"}],"spacing":7,"keep_on_land":false,"adapts":false,"seed":i});
        call(&r(), &mut s, "scatter.fill", wood).unwrap();
    }
    let (before, had) = (hash(&s), standing(&s).len());
    assert!(had > 2 * fantasymapcraft_tools::object::MAX_IDS, "{had}");
    assert_eq!(erase(&mut s, json!({"path":[[0, 190],[1200, 190]],"radius":300,"slots":["terrain.hill"]}))["count"], json!(had));
    assert!(standing(&s).is_empty());
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

/// It says what it takes away before it takes anything: kinds, or every kind, and never both or neither.
#[test]
fn a_stroke_names_its_kinds_or_says_every_kind() {
    let mut s = symbol_session();
    place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0}));
    let before = hash(&s);
    for wrong in [json!({}), json!({"slots":[]}), json!({"slots":["terrain.hill"],"every_kind":true}), json!({"every_kind":true,"radius":0})] {
        let mut p = json!({"path":[[0, 0]],"radius":10});
        p.as_object_mut().unwrap().extend(wrong.as_object().unwrap().clone());
        assert!(call(&r(), &mut s, "object.erase", p.clone()).is_err(), "{p}");
    }
    assert_eq!(hash(&s), before);
}

/// What was put in a group of its own, and another layer's fill, stay, though they stand under the brush; and so does what is in a
/// group that is locked or hidden, also when its layer is the one named. One undo brings back all that a stroke took from a fill and
/// beside it.
#[test]
fn groups_and_other_layers_fills_stay_and_one_undo_brings_all_back() {
    let mut s = symbol_session();
    let area = json!([[[0, 0], [120, 0], [120, 40], [0, 40]]]);
    let wood = |layer: Value| json!({"polygon":area,"mix":[{"slot":"terrain.hill"}],"spacing":8,"keep_on_land":false,"seed":4,"layer":layer});
    let lower = s.map().unwrap().layer(CoreKind::WorldTerrain).unwrap().insert_into.0.raw();
    let upper = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Upper"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let put = |s: &mut Session, x: f64| {
        call(&r(), s, "symbol.place", json!({"slot":"terrain.mountain","x":x,"y":20,"layer":lower})).unwrap().value["ids"]["object"].as_u64().unwrap()
    };
    let (alone, grouped) = (put(&mut s, 30.0), [put(&mut s, 50.0), put(&mut s, 70.0)]);
    let above: BTreeSet<u64> = {
        let had = ids(&s);
        call(&r(), &mut s, "scatter.fill", wood(json!(upper))).unwrap();
        ids(&s).difference(&had).copied().collect()
    };
    call(&r(), &mut s, "scatter.fill", wood(json!(lower))).unwrap();
    let made = call(&r(), &mut s, "layer.group", json!({"ids":grouped,"name":"Kept"})).unwrap().value;
    let (group, inner) = (&made["groups"][0]["group"], &made["groups"][0]["layer"]);
    let (before, had) = (hash(&s), ids(&s));
    let stroke = |layer: &Value| json!({"path":[[-10, 20],[130, 20]],"radius":60,"every_kind":true,"layer":layer});

    let told = erase(&mut s, stroke(&json!(lower)));
    let stay: BTreeSet<u64> = above.iter().copied().chain(grouped).collect();
    assert!(above.len() > 3 && told["count"].as_u64().unwrap() > 4, "{told}");
    assert_eq!(ids(&s), stay, "only what the layer itself holds goes, {alone} among it");
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!((hash(&s), ids(&s)), (before, had.clone()), "one undo step, the fill's symbols and those beside it");

    for (tool, on, off) in [("layer.set_locked", true, false), ("layer.set_visible", false, true)] {
        call(&r(), &mut s, tool, json!({"layer":group,"on":on})).unwrap();
        assert!(call(&r(), &mut s, "object.erase", stroke(inner)).is_err(), "{tool}: nothing goes from inside such a group");
        assert_eq!(ids(&s), had, "{tool}");
        call(&r(), &mut s, tool, json!({"layer":group,"on":off})).unwrap();
    }
    erase(&mut s, stroke(inner));
    assert!(grouped.iter().all(|id| !ids(&s).contains(id)) && ids(&s).contains(&alone), "named, and open, the group's own go and no other's");
}

/// Kept to what a preview named, a stroke takes nothing that was put there since, and says how many of those named are gone from under
/// it; a locked one stays, counted, as ever.
#[test]
fn a_stroke_kept_to_what_was_shown_takes_no_newcomer() {
    let mut s = symbol_session();
    let shown: Vec<u64> = (0..4).map(|k| place(&mut s, json!({"slot":"terrain.mountain","x":k * 10,"y":0}))).collect();
    let stroke = json!({"path":[[0, 0], [40, 0]],"radius":8,"every_kind":true});
    let preview = call(&r(), &mut s, "object.erase_preview", stroke.clone()).unwrap().value;
    assert_eq!(preview["would_erase"], json!(shown));
    let late = place(&mut s, json!({"slot":"terrain.mountain","x":15,"y":2}));
    call(&r(), &mut s, "object.move", json!({"ids":[shown[1]],"offset":[0, 60]})).unwrap();
    call(&r(), &mut s, "object.set_locked", json!({"ids":[shown[2]],"locked":true})).unwrap();
    let mut kept = stroke;
    kept["only"] = preview["would_erase"].clone();
    let told = erase(&mut s, kept);
    assert_eq!((&told["count"], &told["missed"], &told["locked"]), (&json!(2), &json!(1), &json!(1)), "{told}");
    assert_eq!(ids(&s), BTreeSet::from([shown[1], shown[2], late]));
}
