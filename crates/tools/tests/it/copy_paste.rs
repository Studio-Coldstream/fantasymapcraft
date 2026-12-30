//! `object.copy` and `object.paste` (N-S-35, N-B-08).
use super::*;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::{LineEnd, Payload};
use fantasymapcraft_geom::GridPoint;

fn new(s: &mut Session, name: &str, params: Value) -> u64 {
    call(&fantasymapcraft_tools::registry().unwrap(), s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap()
}
fn payload(s: &Session, raw: u64) -> Payload {
    s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap().payload().clone()
}
fn raws(v: &Value) -> Vec<u64> {
    v.as_array().unwrap().iter().map(|i| i.as_u64().unwrap()).collect()
}

/// What was taken from one map goes into another that never held it: each thing in the core layer it came from, in the same
/// order and as far from the others, a province under the copy of its realm, a fill's symbol as one placed by hand and a
/// river joined to nothing; one undo takes all of it away.
#[test]
fn a_copy_goes_into_another_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut from = symbol_session();
    let land = fill(&mut from, json!([[[0, 0], [80, 0], [80, 80], [0, 80]]]));
    let forest = new(&mut from, "scatter.fill", crate::scatter::forest(json!([[[10, 10], [50, 10], [50, 50], [10, 50]]]), 3));
    let tree = *crate::scatter::instances(&from, forest).keys().next().unwrap();
    let peak = place(&mut from, json!({"slot":"terrain.mountain","x":60,"y":60}));
    let river = new(&mut from, "river.draw", json!({"steps":[[60,30],[95,30]],"seed":2}));
    let west = new(&mut from, "realm.draw", json!({"name":"West","colour":"realm_1","rings":[[[0,0],[40,0],[40,40],[0,40]]]}));
    let march = new(&mut from, "realm.draw", json!({"name":"March","colour":"realm_2","parent":west,"rings":[[[0,0],[20,0],[20,20],[0,20]]]}));

    let out = call(&r, &mut from, "object.copy", json!({"ids":[march, peak, land, river, tree, west]})).unwrap();
    assert_eq!(raws(&out.value["left_out"]), [land], "painted land is left out");
    assert!(out.notices.iter().any(|n| n.english().contains("painted land")), "and why is said");
    let copied = raws(&out.value["copied"]);
    // As text and back, as a file keeps it.
    let arrangement: Value = serde_json::from_str(&out.value["arrangement"].to_string()).unwrap();

    let mut to = symbol_session();
    let before = hash(&to);
    let out = call(&r, &mut to, "object.paste", json!({"arrangement":arrangement,"at":[500, -300]})).unwrap().value;
    let pasted = raws(&out["pasted"]);
    assert_eq!(pasted.len(), copied.len());
    let of = |raw: u64| pasted[copied.iter().position(|&c| c == raw).unwrap()];
    let core = |s: &mut Session, raw: u64| call(&r, s, "object.describe", json!({"id":raw})).unwrap().value["core"].clone();
    for &raw in &copied {
        assert_eq!(core(&mut from, raw), core(&mut to, of(raw)));
    }
    let at = |s: &Session, raw| match payload(s, raw) {
        Payload::Instance { xform, area, .. } => (xform.point(), area),
        other => panic!("{other:?}"),
    };
    let ((p, owner), (q, own)) = (at(&from, tree), at(&to, of(tree)));
    assert!(owner.is_some() && own.is_none(), "placed by hand");
    let by = GridPoint::new(q.x - p.x, q.y - p.y);
    let moved = |p: GridPoint| GridPoint::new(p.x + by.x, p.y + by.y);
    assert_eq!(at(&to, of(peak)).0, moved(at(&from, peak).0), "as far from the tree as it was");
    let (Payload::Line(a), Payload::Line(b)) = (payload(&from, river), payload(&to, of(river))) else { panic!() };
    assert_eq!(b.steps, a.steps.iter().map(|&p| moved(p)).collect::<Vec<_>>());
    assert!(a.ends != [LineEnd::Free; 2] && b.ends == [LineEnd::Free; 2], "the sea it met is not there");
    let Payload::Realm(march) = payload(&to, of(march)) else { panic!() };
    assert_eq!(march.parent.map(ObjectId::raw), Some(of(west)));
    to.map().unwrap().check_network().unwrap();

    call(&r, &mut to, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&to), before);
}

/// What a copied thing names and was not copied with it is named no longer: another map's object may have that id.
#[test]
fn a_province_copied_without_its_realm_is_a_realm() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    fill(&mut s, json!([[[0, 0], [80, 0], [80, 80], [0, 80]]]));
    let west = new(&mut s, "realm.draw", json!({"name":"West","colour":"realm_1","rings":[[[0,0],[40,0],[40,40],[0,40]]]}));
    let march = new(&mut s, "realm.draw", json!({"name":"March","colour":"realm_2","parent":west,"rings":[[[0,0],[20,0],[20,20],[0,20]]]}));
    let taken = call(&r, &mut s, "object.copy", json!({"ids":[march]})).unwrap().value;
    let out = call(&r, &mut s, "object.paste", json!({"arrangement":taken["arrangement"]})).unwrap().value;
    let Payload::Realm(realm) = payload(&s, raws(&out["pasted"])[0]) else { panic!() };
    assert_eq!(realm.parent, None);
}

/// On a grid, what stood on it does again, wherever the middle is asked for.
#[test]
fn what_stood_on_the_grid_does_after_a_paste() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = crate::battle::battle(vec![crate::battle::set_pack()], 1024);
    let props = [[40.0, 40.0], [173.0, 91.0], [260.0, 310.0]].map(|[x, y]| new(&mut s, "symbol.place", json!({"slot":"prop.crate","x":x,"y":y})));
    let side = s.map().unwrap().cell_side();
    let on = |s: &Session, raw| match payload(s, raw) {
        Payload::Instance { xform, .. } => (xform.x.rem_euclid(side), xform.y.rem_euclid(side)),
        other => panic!("{other:?}"),
    };
    let taken = call(&r, &mut s, "object.copy", json!({"ids":props})).unwrap().value;
    let out = call(&r, &mut s, "object.paste", json!({"arrangement":taken["arrangement"],"at":[401.3, 77.7]})).unwrap().value;
    for (was, now) in props.iter().zip(raws(&out["pasted"])) {
        assert_eq!(on(&s, *was), on(&s, now));
    }
    // From a map of other cells it cannot be: said.
    let mut wider = taken["arrangement"].clone();
    wider["cell"] = json!(wider["cell"].as_f64().unwrap() * 2.0);
    let out = call(&r, &mut s, "object.paste", json!({"arrangement":wider})).unwrap();
    assert!(out.notices.iter().any(|n| n.english().contains("another size")));
}

/// An arrangement may come from anywhere: one that this map cannot hold as it is places nothing at all, and says which thing
/// and why.
#[test]
fn an_arrangement_this_map_cannot_hold_is_refused_whole() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let a = place(&mut s, json!({"slot":"terrain.mountain","x":0,"y":0}));
    let b = place(&mut s, json!({"slot":"terrain.mountain","x":60,"y":60}));
    let good = call(&r, &mut s, "object.copy", json!({"ids":[a, b]})).unwrap().value["arrangement"].clone();
    let edge = s.map().unwrap().meta().limits.max_extent_mu();
    let before = hash(&s);
    let mut refuse = |edit: &dyn Fn(&mut Value), at: Value, says: &str| {
        let mut bad = good.clone();
        edit(&mut bad);
        let e = call(&r, &mut s, "object.paste", json!({"arrangement":bad,"at":at})).unwrap_err().message().english();
        assert!(e.contains(says), "{says}: {e}");
        assert_eq!(hash(&s), before, "{says}: the map changed");
    };
    let here = json!([0, 0]);
    refuse(&|a| a["map"] = json!("city"), here.clone(), "city map");
    refuse(&|a| a["version"] = json!(2), here.clone(), "version 2");
    refuse(&|a| a["things"] = json!([]), here.clone(), "1 to 1024");
    refuse(&|a| a["things"][1]["core"] = json!("world.names"), here.clone(), "Thing 2");
    refuse(&|a| a["things"][1]["core"] = json!("city.houses"), here.clone(), "Thing 2");
    refuse(&|a| a["things"][1]["content"]["payload"]["instance"]["choice"]["slot"]["slot"] = json!("terrain.nothing"), here.clone(), "terrain.nothing");
    refuse(&|a| a["things"][1]["content"]["payload"]["instance"]["xform"]["scale"] = json!(0), here.clone(), "Thing 2");
    refuse(&|a| a["things"][1]["content"]["payload"]["instance"]["xform"]["x"] = json!(i64::MAX), here.clone(), "Thing 2");
    refuse(&|a| a["things"][1]["content"]["name"] = json!("a\u{202e}b"), here.clone(), "Thing 2");
    refuse(&|a| a["things"][1]["content"] = json!({"name": "x"}), here, "Thing 2");
    // One of the two over the map's edge.
    refuse(&|_| {}, json!([edge, 0]), "Thing 2");

    call(&r, &mut s, "layer.set_locked", json!({"core":"world.terrain","on":true})).unwrap();
    let e = call(&r, &mut s, "object.paste", json!({"arrangement":good})).unwrap_err().message().english();
    assert!(e.contains("locked"), "{e}");
}

/// Provinces that no command would make are refused: in a ring, or of what is not a realm.
#[test]
fn provinces_no_command_would_make_are_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    fill(&mut s, json!([[[0, 0], [80, 0], [80, 80], [0, 80]]]));
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":60,"y":60}));
    let west = new(&mut s, "realm.draw", json!({"name":"West","colour":"realm_1","rings":[[[0,0],[40,0],[40,40],[0,40]]]}));
    let march = new(&mut s, "realm.draw", json!({"name":"March","colour":"realm_2","parent":west,"rings":[[[0,0],[20,0],[20,20],[0,20]]]}));
    let good = call(&r, &mut s, "object.copy", json!({"ids":[peak, west, march]})).unwrap().value["arrangement"].clone();
    let at = |name: &str| good["things"].as_array().unwrap().iter().position(|t| t["content"]["name"] == name).unwrap();
    let (west, march) = (at("West"), at("March"));
    let peak = 3 - west - march;
    let before = hash(&s);
    for (of, says) in [(march, "in a ring"), (west, "in a ring"), (peak, "not a realm")] {
        let mut bad = good.clone();
        bad["things"][west]["content"]["payload"]["realm"]["parent"] = json!(of + 1);
        let e = call(&r, &mut s, "object.paste", json!({"arrangement":bad})).unwrap_err().message().english();
        assert!(e.contains(says), "{says}: {e}");
        assert_eq!(hash(&s), before);
    }
    call(&r, &mut s, "object.paste", json!({"arrangement":good})).unwrap();
}

/// What another kind of map draws with does not come in with an arrangement that says it is of this kind, by a symbol pinned
/// to its pack, nor does a quarter whose houses no pack here has.
#[test]
fn symbols_this_map_cannot_draw_are_refused_wherever_they_stand() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut town = crate::facing::town();
    let ward = call(&r, &mut town, "houses.quarter", json!({"outline":[[-100,10],[60,10],[60,90],[-100,90]]})).unwrap().value["quarter"].as_u64().unwrap();
    let mut taken = call(&r, &mut town, "object.copy", json!({"ids":[ward]})).unwrap().value["arrangement"].clone();
    taken["things"][0]["content"]["payload"]["quarter"]["style"]["mix"][0]["symbol"]["slot"]["slot"] = json!("town.nothing");
    let e = call(&r, &mut town, "object.paste", json!({"arrangement":taken})).unwrap_err().message().english();
    assert!(e.contains("town.nothing"), "{e}");

    let set = crate::battle::set_pack();
    let key = set.key();
    let mut s = symbol_session().with_packs([set, fantasymapcraft_tools::packs::dev_world_pack().unwrap()]);
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":60,"y":60}));
    let mut taken = call(&r, &mut s, "object.copy", json!({"ids":[peak]})).unwrap().value["arrangement"].clone();
    let pack = json!({"id":key.id.as_str(),"version":key.version,"content_hash":key.content_hash});
    taken["things"][0]["content"]["payload"]["instance"]["choice"] = json!({"pinned":{"pack":pack,"symbol":"crate.1"}});
    let e = call(&r, &mut s, "object.paste", json!({"arrangement":taken})).unwrap_err().message().english();
    assert!(e.contains("not for world maps"), "{e}");
}

/// A name goes into a map whose look has not its text style in one that look has, and that is said; one the look has stays.
#[test]
fn a_name_takes_a_style_the_map_has() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let name = new(&mut s, "label.add", json!({"text":"Harrow","style":"names.default","anchor":{"point":[5,5]}}));
    let taken = call(&r, &mut s, "object.copy", json!({"ids":[name]})).unwrap().value["arrangement"].clone();
    let mut paste = |a: &Value| {
        let out = call(&r, &mut s, "object.paste", json!({"arrangement":a})).unwrap();
        let Payload::Label(l) = payload(&s, raws(&out.value["pasted"])[0]) else { panic!() };
        (l.style.as_str().to_owned(), out.notices.iter().any(|n| n.english().contains("text style")))
    };
    assert_eq!(paste(&taken), ("names.default".to_owned(), false));
    let mut other = taken.clone();
    other["things"][0]["content"]["payload"]["label"]["style"] = json!("names.nowhere");
    let (style, said) = paste(&other);
    assert!(style != "names.nowhere" && said, "{style}, {said}");
}

/// Things go into the user layer named in their core layer, and where none is into the one new content goes into. Two in one core layer, a
/// group, or a locked one changes nothing.
#[test]
fn a_paste_goes_into_the_layers_named() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let peak = place(&mut s, json!({"slot":"terrain.mountain","x":60,"y":60}));
    let name = new(&mut s, "label.add", json!({"text":"Harrow","style":"names.default","anchor":{"point":[5,5]}}));
    let taken = call(&r, &mut s, "object.copy", json!({"ids":[peak, name]})).unwrap().value["arrangement"].clone();
    let mut add = |params: Value| call(&r, &mut s, "layer.add", params).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let own = add(json!({"core":"world.terrain","name":"Own"}));
    let other = add(json!({"core":"world.terrain","name":"Other"}));
    let group = add(json!({"core":"world.names","name":"Group","group":true}));
    let out = call(&r, &mut s, "object.paste", json!({"arrangement":taken,"layers":[own]})).unwrap();
    let pasted = raws(&out.value["pasted"]);
    let lies = |s: &Session, id: u64| {
        let mut nodes = s.map().unwrap().layers().iter().flat_map(|c| c.nodes.iter().map(move |n| (c.insert_into, n)));
        nodes.find(|(_, n)| n.objects().iter().any(|o| o.raw() == id)).map(|(first, n)| (n.id == first, n.id.0.raw())).unwrap()
    };
    let at: Vec<_> = pasted.iter().map(|id| lies(&s, *id)).collect();
    assert!(at.contains(&(false, own)) && at.iter().any(|(first, _)| *first), "{at:?}");
    let before = hash(&s);
    for bad in [json!([own, other]), json!([group]), json!([peak]), json!([0])] {
        assert!(call(&r, &mut s, "object.paste", json!({"arrangement":taken,"layers":bad})).is_err(), "{bad}");
    }
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "layer.set_locked", json!({"layer":own,"on":true})).unwrap();
    assert!(call(&r, &mut s, "object.paste", json!({"arrangement":taken,"layers":[own]})).unwrap_err().message().english().contains("locked"));
}
