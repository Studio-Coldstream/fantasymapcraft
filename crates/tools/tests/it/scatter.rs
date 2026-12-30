//! The scatter commands (R5 SC4, E3.2, E3.3): fills, previews, updates, re-derivations and sprays
//! over generated test maps (an island and a lake painted here).
use super::*;
use std::collections::BTreeMap;

use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, FillArea, FillSource, LayerTarget, LoadedMap, Map, Payload, PlacementOverrides, SlotKey, SourceRef, SourceRole, SymbolChoice, Xform,
};
use fantasymapcraft_engine::ToolError;

fn r() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

/// The square `[x0, y0]`–`[x1, y1]` as one ring in map units.
pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

fn packs() -> Vec<fantasymapcraft_pack::Pack> {
    vec![fantasymapcraft_engine::looks::development_pack().unwrap(), fantasymapcraft_tools::packs::dev_world_pack().unwrap()]
}

/// A session on `map` with the development look and packs.
fn reopened(map: Map) -> Session {
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    Session::with_map(map, None).unwrap().with_look(look).with_packs(packs())
}

/// A world with an island (land 0–200 map units square) and a lake on it (water 60–100 square):
/// the session, the island's id and the lake's.
pub fn island() -> (Session, u64, u64) {
    let mut s = symbol_session();
    let land = fill(&mut s, json!([rect(0.0, 0.0, 200.0, 200.0)]));
    let lake = fill(&mut s, json!([rect(60.0, 60.0, 100.0, 100.0)]));
    // The second region becomes water: moved from the land layer to the water layer.
    let map = s.map().unwrap();
    let object = ObjectId::from_raw(lake).unwrap();
    let content = map.object(object).unwrap().content().clone();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let map = map.without_object(object).unwrap();
    let (map, lake) = map.with_new_object(CoreKind::WorldWater, None, content, &mut bk).unwrap();
    (reopened(map), land, lake.raw())
}

/// A fill's parameters over `rings`, mountains and hills, kept on land.
pub fn forest(rings: Value, seed: u64) -> Value {
    json!({
        "polygon": rings,
        "mix": [{"slot":"terrain.mountain","weight":2},{"slot":"terrain.hill"}],
        "spacing": 8,
        "keep_on_land": true,
        "seed": seed,
    })
}

/// A spray stroke's parameters along `from`–`to`, sampled every 2 map units by a pen.
pub fn stroke(from: [f64; 2], to: [f64; 2], seed: u64) -> Value {
    let n = 60;
    let samples: Vec<Value> = (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            json!({"t_ms": i as f64 * 8.0, "x": from[0] + (to[0] - from[0]) * t, "y": from[1] + (to[1] - from[1]) * t, "scale": 0.5, "pressure": 0.6})
        })
        .collect();
    json!({"device":"pen","samples":samples,"mix":[{"slot":"terrain.mountain"}],"spacing":6,"half_width":6,"keep_on_land":true,"seed":seed})
}

/// The instances that name fill `fill`: id to (slot, transform, overrides).
pub fn instances(s: &Session, fill: u64) -> BTreeMap<u64, (SlotKey, Xform, PlacementOverrides)> {
    let fill = ObjectId::from_raw(fill).unwrap();
    s.map()
        .unwrap()
        .objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Instance { area: Some((a, slot)), xform, placement, .. } if *a == fill => Some((o.id().raw(), (*slot, *xform, *placement))),
            _ => None,
        })
        .collect()
}

fn area(s: &Session, fill: u64) -> FillArea {
    match s.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).unwrap().payload() {
        Payload::FillArea(a) => a.clone(),
        other => panic!("not a fill area: {other:?}"),
    }
}

/// The map-unit point of a transform.
fn mu(x: &Xform) -> [f64; 2] {
    let (a, b) = x.point().to_mu();
    [a.0, b.0]
}

/// Whether `p` lies in the square `[lo, hi]` with a margin of `m` (positive: well inside).
fn within(p: [f64; 2], lo: f64, hi: f64, m: f64) -> bool {
    p.iter().all(|&v| v >= lo + m && v <= hi - m)
}

/// The instances a preview lists, as (slot, x, y) sorted.
fn listed(shown: &Value) -> Vec<(Value, i64, i64)> {
    let mut v: Vec<_> = shown["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["slot"].clone(), (i["x"].as_f64().unwrap() * 1024.0).round() as i64, (i["y"].as_f64().unwrap() * 1024.0).round() as i64))
        .collect();
    v.sort_by_key(|a| (a.1, a.2));
    v
}

fn keep(params: &Value, shown: &Value) -> Value {
    let mut p = params.clone();
    p["stamp"] = shown["stamp"].clone();
    p
}

/// E3.3: the preview shows exactly what Keep commits, kept on land (E3.2: none in the lake or the
/// sea).
#[test]
fn the_fill_preview_equals_its_commit_and_keeps_to_land() {
    let (mut s, _, _) = island();
    let ask = forest(json!([rect(-60.0, -60.0, 260.0, 260.0)]), 5);
    let shown = call(&r(), &mut s, "scatter.preview", json!({"fill": ask, "instances": true})).unwrap().value;
    let made = call(&r(), &mut s, "scatter.fill", keep(&ask, &shown)).unwrap().value;
    assert_eq!(made["digest"], shown["digest"], "the committed instances are the previewed ones");
    let fill = made["fill"].as_u64().unwrap();
    let placed = instances(&s, fill);
    assert!(placed.len() > 50, "a fill of an island holds many symbols: {}", placed.len());
    let mut committed: Vec<_> = placed.values().map(|(slot, x, _)| (json!([slot.cell[0], slot.cell[1], slot.ordinal]), x.x, x.y)).collect();
    committed.sort_by_key(|a| (a.1, a.2));
    assert_eq!(committed, listed(&shown));
    for (_, x, _) in placed.values() {
        let p = mu(x);
        assert!(within(p, 0.0, 200.0, 0.0), "{p:?} is off the island");
        assert!(!within(p, 60.0, 100.0, 0.0), "{p:?} is in the lake");
    }
}

/// E3.3: a spray's ghosts equal what is committed when nothing they read changed, and the same
/// samples give the same instances (the editor sends the samples an agent sends: V5).
#[test]
fn the_spray_preview_equals_its_commit() {
    let (mut s, _, _) = island();
    let ask = stroke([10.0, 30.0], [190.0, 150.0], 3);
    let shown = call(&r(), &mut s, "scatter.preview", json!({"spray": ask, "instances": true})).unwrap().value;
    assert!(shown["placed"].as_u64().unwrap() > 5, "{shown}");
    let mut other = island().0;
    let again = call(&r(), &mut other, "scatter.preview", json!({"spray": ask, "instances": true})).unwrap().value;
    assert_eq!(again["digest"], shown["digest"], "the same samples give the same instances");
    let made = call(&r(), &mut s, "scatter.spray", keep(&ask, &shown)).unwrap().value;
    assert_eq!(made["digest"], shown["digest"]);
    let ids = made["instances"].as_array().unwrap();
    assert_eq!(ids.len() as u64, shown["placed"].as_u64().unwrap());
    let map = s.map().unwrap();
    for raw in ids {
        let Payload::Instance { xform, area, .. } = map.object(ObjectId::from_raw(raw.as_u64().unwrap()).unwrap()).unwrap().payload() else { panic!() };
        assert!(area.is_none(), "sprayed symbols are placed by hand");
        let p = mu(xform);
        assert!(within(p, 0.0, 200.0, 0.0) && !within(p, 60.0, 100.0, 0.0), "{p:?} is off the land");
    }
    // Committed without a stamp, the same seed gives the same instances too.
    let mut third = island().0;
    let direct = call(&r(), &mut third, "scatter.spray", ask).unwrap().value;
    assert_eq!(direct["digest"], shown["digest"]);
}

/// #477: a spray of as many samples as its schema advertises, drawn fast enough that every sample
/// and the flush give a point of the path (the worst case: as many points as the spray takes), is
/// placed; one more sample is refused by the parameter check, before any work, nothing staged.
#[test]
fn a_spray_at_its_advertised_sample_bound_is_placed_and_one_more_is_refused() {
    use fantasymapcraft_base::{Sample, Tool};
    use fantasymapcraft_stroke::{Device, DeviceDefaults, Hand};
    let r = r();
    let advertised = r.descriptor(r.get("scatter.spray").unwrap())["inputSchema"]["properties"]["samples"]["maxItems"].as_u64().unwrap() as usize;
    // A pen at about 2,500 pixels a second, sampled at 60 Hz, along an arch across the island:
    // each sample a knot, and the flush one more (the Hand's lag).
    let arch = |n: usize| -> Vec<Sample> {
        (0..n)
            .map(|i| {
                let u = i as f64 / advertised as f64;
                let t_ms = i as f64 * 1000.0 / 60.0;
                Sample {
                    t_ms,
                    x: 10.0 + 180.0 * u,
                    y: 30.0 + 560.0 * u * (1.0 - u),
                    scale: 5e-4,
                    pressure: Some(0.5),
                    tilt: None,
                    twist: None,
                    tool: Tool::Pen,
                }
            })
            .collect()
    };
    let mut hand = Hand::new(DeviceDefaults::for_device(Device::Pen), Device::Pen).unwrap();
    let tail = hand.push(&arch(advertised)).unwrap();
    let mut knots: Vec<_> = tail.final_knots.iter().chain(&hand.flush()).map(|k| (k.x, k.y)).collect();
    knots.dedup();
    assert_eq!(knots.len(), fantasymapcraft_tools::scatter::MAX_SPINE, "the stroke reaches the spray's most points");
    let spray = |n: usize| {
        let samples: Vec<Value> = arch(n).iter().map(|s| json!({"t_ms": s.t_ms, "x": s.x, "y": s.y, "scale": s.scale, "pressure": 0.5})).collect();
        json!({"device":"pen","samples":samples,"mix":[{"slot":"terrain.hill"}],"spacing":24,"half_width":4,"seed":7})
    };
    let (mut s, _, _) = island();
    let shown = call(&r, &mut s, "scatter.preview", json!({"spray": spray(advertised)})).unwrap().value;
    assert!(shown["placed"].as_u64().unwrap() > 0, "{shown}");
    let made = call(&r, &mut s, "scatter.spray", spray(advertised)).unwrap().value;
    assert_eq!(made["digest"], shown["digest"]);
    let before = hash(&s);
    for name in ["scatter.spray", "scatter.preview"] {
        let params = if name == "scatter.spray" { spray(advertised + 1) } else { json!({"spray": spray(advertised + 1)}) };
        let e = call(&r, &mut s, name, params).unwrap_err().error;
        assert!(matches!(e, ToolError::BadParams { .. }), "{name}: {e:?}");
        assert_eq!(s.pending().count(), 0, "{name}: nothing staged");
    }
    assert_eq!(hash(&s), before);
}

/// D110: an object's area, the shapes to keep off and to stay on are stored as references, not
/// as copied geometry, and survive writing the map out and reading it back.
#[test]
fn sources_are_stored_by_reference_and_survive_save_and_reload() {
    let (mut s, land, lake) = island();
    let realm =
        call(&r(), &mut s, "realm.draw", json!({"name":"North","colour":"realm_1","rings":[rect(0.0, 0.0, 200.0, 120.0)]})).unwrap().value["ids"]["object"]
            .as_u64()
            .unwrap();
    let ask = json!({
        "object": land, "mix": [{"slot":"terrain.hill"}], "spacing": 8,
        "avoid": [{"core":"world.water"},{"object":lake}], "bound": [{"object":realm}], "seed": 2,
    });
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let a = area(&s, fill);
    let id = |raw: u64| ObjectId::from_raw(raw).unwrap();
    let expected = vec![
        FillSource { role: SourceRole::Area, of: SourceRef::Object(id(land)) },
        FillSource { role: SourceRole::Bound, of: SourceRef::Object(id(realm)) },
        FillSource { role: SourceRole::Avoid, of: SourceRef::Object(id(lake)) },
        FillSource { role: SourceRole::Avoid, of: SourceRef::Core(CoreKind::WorldWater) },
    ];
    assert_eq!(a.sources, expected);
    // The area is the island's as it was derived; the lake and the realm are not cut into it.
    let island = match s.map().unwrap().object(id(land)).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.outline.to_region(),
        _ => unreachable!(),
    };
    assert_eq!(a.shape, island);
    for (_, x, _) in instances(&s, fill).values() {
        let p = mu(x);
        assert!(p[1] <= 120.0 && !within(p, 60.0, 100.0, 0.0), "{p:?} is outside the realm or in the lake");
    }
    // A stored source that is gone is passed over and said, also when other sources are given.
    {
        let mut s = s.clone();
        call(&r(), &mut s, "object.delete", json!({"ids":[realm]})).unwrap();
        let out = call(&r(), &mut s, "scatter.update", json!({"fill":fill,"avoid":[{"core":"world.water"}]})).unwrap();
        assert!(out.notices.iter().any(|m| m.english().contains(&realm.to_string())), "{:?}", out.notices);
    }
    let bytes = serde_json::to_vec(s.map().unwrap()).unwrap();
    let back = serde_json::from_slice::<LoadedMap>(&bytes).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    assert_eq!(back.semantic_hash(), hash(&s));
    let Payload::FillArea(b) = back.object(id(fill)).unwrap().payload() else { panic!() };
    assert_eq!(b.sources, expected);
}

/// E3.2 through the commands: re-deriving after the land grew places symbols on the new land and
/// keeps what was moved by hand and what was deleted (its tombstone keeps the slot empty).
#[test]
fn rederiving_follows_the_land_and_keeps_pins_and_tombstones() {
    let (mut s, _, _) = island();
    // Switched off (frozen), so the land drawn below does not re-arrange it: derived by hand.
    let mut ask = forest(json!([rect(-60.0, -60.0, 400.0, 260.0)]), 7);
    ask["adapts"] = json!(false);
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let before = instances(&s, fill);
    let mut ids = before.keys().copied();
    let (moved, deleted, pinned) = (ids.next().unwrap(), ids.next().unwrap(), ids.next().unwrap());
    call(&r(), &mut s, "object.transform", json!({"ids":[moved],"move_by":[1.5,0]})).unwrap();
    // A mirror by hand pins the instance (its record has no flag of its own for it).
    call(&r(), &mut s, "object.transform", json!({"ids":[pinned],"flip":"toggle"})).unwrap();
    let pin = instances(&s, fill)[&pinned];
    assert!(pin.2.pinned);
    let out = call(&r(), &mut s, "object.delete", json!({"ids":[deleted]})).unwrap().value;
    assert_eq!(out["tombstoned"], json!([deleted]));
    let gone = instances(&s, fill)[&deleted];
    assert!(gone.2.tombstone, "a deleted instance of a fill stays as a tombstone");
    let moved_to = instances(&s, fill)[&moved].1;
    // More land, east of the island.
    fill_land(&mut s, rect(200.0, 0.0, 350.0, 200.0));
    let derived = hash(&s);
    let out = call(&r(), &mut s, "scatter.rederive", json!({"fill":fill})).unwrap().value;
    assert!(out["created"].as_u64().unwrap() > 0, "the new land gets symbols: {out}");
    let after = instances(&s, fill);
    assert!(after.values().any(|(_, x, _)| mu(x)[0] > 210.0), "symbols stand on the new land");
    assert_eq!(after[&moved].1, moved_to, "the hand move is kept");
    assert_eq!(after[&pinned], pin, "the pin is kept as it was");
    assert!(after[&deleted].2.tombstone, "the tombstone is kept");
    assert!(!after.iter().any(|(id, (slot, _, p))| *id != deleted && *slot == gone.0 && !p.tombstone), "the deleted slot is not filled again");
    for (id, (_, x, _)) in &after {
        if *id != moved && *id != pinned {
            let p = mu(x);
            assert!(within(p, 0.0, 350.0, 0.0) && p[1] <= 200.0 && !within(p, 60.0, 100.0, 0.0), "{p:?} is off the land");
        }
    }
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), derived, "one undo step");
}

/// Adds a land region.
fn fill_land(s: &mut Session, ring: Value) {
    call(&r(), s, "land.fill_polygon", json!({"rings":[ring]})).unwrap();
}

/// E3.2 through the commands: an area edit keeps every instance whose cells it does not reach, by
/// id and transform.
#[test]
fn an_area_edit_keeps_the_instances_far_from_it() {
    let (mut s, _, _) = island();
    let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 11);
    ask["keep_on_land"] = json!(false);
    ask["spacing"] = json!(4);
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let before = instances(&s, fill);
    // One corner moved out: the change lies at x ≥ 200 or y ≥ 200.
    let moved = json!([[[0, 0], [200, 0], [215, 230], [0, 200]]]);
    let out = call(&r(), &mut s, "scatter.update", json!({"fill":fill,"polygon":moved})).unwrap().value;
    assert!(out["created"].as_u64().unwrap() > 0, "{out}");
    let after = instances(&s, fill);
    // Six spacings (24 map units) and a footprint away from the change keep their id and place.
    let far: Vec<_> = before.iter().filter(|(_, (_, x, _))| mu(x).iter().all(|&v| v < 200.0 - 24.0 - 8.0)).collect();
    assert!(far.len() > 500, "{}", far.len());
    for (id, v) in far {
        assert_eq!(after.get(id), Some(v), "instance {id}, far from the edit, changed");
    }
}

/// E3.2: the same seed gives the same instances, another seed others; a fresh session replaying
/// the same edits reaches the same hash.
#[test]
fn the_same_seed_gives_the_same_instances_and_replays_to_the_same_hash() {
    let run = |seed: u64| {
        let (mut s, _, _) = island();
        let made = call(&r(), &mut s, "scatter.fill", forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), seed)).unwrap().value;
        let fill = made["fill"].as_u64().unwrap();
        call(&r(), &mut s, "scatter.update", json!({"fill":fill,"density":0.6})).unwrap();
        call(&r(), &mut s, "scatter.spray", stroke([10.0, 30.0], [190.0, 150.0], seed)).unwrap();
        (made["digest"].clone(), hash(&s))
    };
    let (a, b, c) = (run(9), run(9), run(10));
    assert_eq!(a, b);
    assert_ne!(a.0, c.0, "another seed places other instances");
}

/// Each edit is one undo step: undo restores the hash, redo the result.
#[test]
fn each_scatter_edit_is_one_undo_step() {
    let (mut s, _, _) = island();
    let before = hash(&s);
    let made = call(&r(), &mut s, "scatter.fill", forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4)).unwrap().value;
    let fill = made["fill"].as_u64().unwrap();
    let mut steps = vec![(before, hash(&s))];
    for (name, params) in [
        ("scatter.update", json!({"fill":fill,"density":0.5,"seed":8})),
        ("scatter.rederive", json!({"fill":fill})),
        ("scatter.update", json!({"fill":fill,"lasso":[[0,0],[150,0],[150,150],[0,150]]})),
        ("scatter.spray", stroke([10.0, 30.0], [190.0, 150.0], 1)),
    ] {
        let was = hash(&s);
        call(&r(), &mut s, name, params).unwrap();
        steps.push((was, hash(&s)));
    }
    for (was, now) in steps.iter().rev() {
        assert_eq!(hash(&s), *now);
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), *was);
    }
    for (_, now) in &steps {
        call(&r(), &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), *now);
    }
}

/// §3.4: Keep after the fill's instances changed by hand, or after the fill itself changed, is
/// refused with `base_changed`; a stamp sent with other parameters is a bad parameter.
#[test]
fn a_keep_after_the_fill_or_its_instances_changed_is_refused_with_base_changed() {
    let (mut s, _, _) = island();
    let fill = call(&r(), &mut s, "scatter.fill", forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4)).unwrap().value["fill"].as_u64().unwrap();
    let some = *instances(&s, fill).keys().next().unwrap();
    let changes: [(&str, Value); 2] = [("object.transform", json!({"ids":[some],"rotate_by":30})), ("scatter.update", json!({"fill":fill,"density":0.3}))];
    // A shape it keeps off changes: a realm drawn into the layer it avoids.
    {
        let mut s = s.clone();
        let ask = json!({"fill":fill,"avoid":[{"core":"world.realms"}]});
        let shown = call(&r(), &mut s, "scatter.preview", json!({"update": ask})).unwrap().value;
        call(&r(), &mut s, "realm.draw", json!({"name":"Waste","colour":"realm_2","rings":[rect(10.0, 10.0, 50.0, 50.0)]})).unwrap();
        assert_eq!(call(&r(), &mut s, "scatter.update", keep(&ask, &shown)).unwrap_err().error, ToolError::BaseChanged, "an avoided layer changed");
    }
    for (name, change) in changes {
        let mut s = s.clone();
        let ask = json!({"fill":fill,"spacing":9});
        let shown = call(&r(), &mut s, "scatter.preview", json!({"update": ask})).unwrap().value;
        let mut other = ask.clone();
        other["spacing"] = json!(10);
        assert!(matches!(call(&r(), &mut s, "scatter.update", keep(&other, &shown)).unwrap_err().error, ToolError::BadParams { .. }));
        call(&r(), &mut s, name, change).unwrap();
        let was = hash(&s);
        assert_eq!(call(&r(), &mut s, "scatter.update", keep(&ask, &shown)).unwrap_err().error, ToolError::BaseChanged, "{name}");
        assert_eq!(hash(&s), was);
        let shown = call(&r(), &mut s, "scatter.preview", json!({"update": ask})).unwrap().value;
        let made = call(&r(), &mut s, "scatter.update", keep(&ask, &shown)).unwrap().value;
        assert_eq!(made["digest"], shown["digest"], "previewed again, it is kept as shown");
    }
}

/// D54: a locked fill, layer, group or core layer, or an instance the edit would change, refuses
/// every scatter edit for every caller, naming the lock, before anything is staged.
#[test]
fn a_locked_fill_layer_or_instance_refuses_every_scatter_edit() {
    let (mut s, _, _) = island();
    let group = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Ranges","group":true})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let layer = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Peaks","parent":group})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4);
    ask["layer"] = json!(layer);
    let fill = call(&r(), &mut s, "scatter.fill", ask.clone()).unwrap().value["fill"].as_u64().unwrap();
    let one = *instances(&s, fill).keys().next().unwrap();
    let node = |raw: u64| LayerTarget::Node(fantasymapcraft_doc::LayerId(ObjectId::from_raw(raw).unwrap()));
    let lock = |map: &Map, raw: u64| {
        let id = ObjectId::from_raw(raw).unwrap();
        let mut c = map.object(id).unwrap().content().clone();
        c.locked = true;
        map.with_object(id, c, &mut Bookkeeping::default()).unwrap()
    };
    let mut spray = stroke([10.0, 30.0], [190.0, 150.0], 1);
    spray["layer"] = json!(layer);
    for target in ["fill", "instance", "layer", "group", "core"] {
        let map = s.map().unwrap();
        let map = match target {
            "fill" => lock(map, fill),
            "instance" => lock(map, one),
            "layer" => map.with_locked(node(layer), true).unwrap(),
            "group" => map.with_locked(node(group), true).unwrap(),
            _ => map.with_locked(LayerTarget::Core(CoreKind::WorldTerrain), true).unwrap(),
        };
        let named = match target {
            "fill" => format!("Fill {fill}"),
            "instance" => format!("Instance {one}"),
            "layer" => "Peaks".to_owned(),
            "group" => "Ranges".to_owned(),
            _ => "world.terrain".to_owned(),
        };
        // An update that removes every instance changes the locked one too; a re-derivation that
        // changes nothing leaves a locked instance as it is.
        let mut commands = vec![("scatter.update", json!({"fill":fill,"density":0.0}))];
        if target != "instance" {
            commands.push(("scatter.rederive", json!({"fill":fill})));
        }
        if !matches!(target, "fill" | "instance") {
            commands.extend([("scatter.fill", ask.clone()), ("scatter.spray", spray.clone())]);
        }
        for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Agent] {
            for (name, params) in &commands {
                let mut s = reopened(map.clone());
                let before = hash(&s);
                let refused = r().invoke(&mut s, name, params.clone(), &Authority::without_files(caller), &CancelToken::new(), &NoProgress).unwrap_err();
                let text = refused.message().english();
                assert!(text.contains("locked") && text.contains(&named), "{name} under a locked {target}: {text}");
                assert_eq!(hash(&s), before);
                assert_eq!(s.pending().count(), 0, "nothing is staged");
            }
        }
    }
}

/// Hostile values are refused by the parameter checks, before the map is read; what only the map
/// can tell (a symbol no pack has, an object without an area, a spacing too narrow for the
/// footprints, an area of too many cells) by `run`, before anything is staged.
#[test]
fn hostile_scatter_values_are_refused_before_anything_is_staged() {
    let (mut s, land, _) = island();
    let symbol = call(&r(), &mut s, "symbol.place", json!({"slot":"terrain.hill","x":5,"y":5})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let base = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4);
    let with = |f: &dyn Fn(&mut Value)| {
        let mut v = base.clone();
        f(&mut v);
        v
    };
    let bad: Vec<(&str, Value)> = vec![
        ("scatter.fill", with(&|v| v["spacing"] = json!(0))),
        ("scatter.fill", with(&|v| v["spacing"] = json!(1e300))),
        ("scatter.fill", with(&|v| v["density"] = json!(1.5))),
        ("scatter.fill", with(&|v| v["edge_falloff"] = json!(-0.1))),
        ("scatter.fill", with(&|v| v["size"] = json!([2, 1]))),
        ("scatter.fill", with(&|v| v["size"] = json!([0, 1]))),
        ("scatter.fill", with(&|v| v["rotation"] = json!([0, 1000]))),
        ("scatter.fill", with(&|v| v["mix"] = json!([]))),
        ("scatter.fill", with(&|v| v["mix"] = json!([{"weight":1}]))),
        ("scatter.fill", with(&|v| v["mix"] = json!([{"slot":"terrain.hill","weight":0}]))),
        ("scatter.fill", with(&|v| v["mix"] = json!(vec![json!({"slot":"terrain.hill"}); 65]))),
        ("scatter.fill", with(&|v| v["polygon"] = json!([[[0, 0], [1, 1]]]))),
        ("scatter.fill", with(&|v| v["polygon"] = json!([[[0, 0], [1e300, 0], [0, 1]]]))),
        ("scatter.fill", with(&|v| v["polygon"] = json!(vec![rect(0.0, 0.0, 1.0, 1.0); 65]))),
        ("scatter.fill", with(&|v| v["lasso"] = json!([[0, 0], [1, 0], [0, 1]]))),
        ("scatter.fill", with(&|v| v["avoid"] = json!(vec![json!({"core":"world.water"}); 64]))),
        ("scatter.fill", with(&|v| v["avoid"] = json!([{"object":0}]))),
        ("scatter.fill", with(&|v| v["bound"] = json!([{"core":"world.nowhere"}]))),
        ("scatter.update", json!({"fill":0})),
        ("scatter.update", json!({"fill":land,"weights":[1, 0]})),
        ("scatter.update", json!({"fill":land,"weights":[1],"mix":[{"slot":"terrain.hill"}]})),
        ("scatter.update", json!({"fill":land,"polygon":[rect(0.0, 0.0, 1.0, 1.0)],"object":land})),
        ("scatter.rederive", json!({"fill":0})),
        ("scatter.spray", with(&|_| {})),
        ("scatter.preview", json!({})),
        ("scatter.preview", json!({"fill":base,"spray":stroke([0.0, 0.0], [1.0, 1.0], 1)})),
        ("scatter.preview", json!({"fill":with(&|v| v["stamp"] = json!({"seed":1,"recipe":"x","recipe_version":1,"request":"0","map":"0"}))})),
    ];
    let mut spray = stroke([0.0, 0.0], [10.0, 10.0], 1);
    spray["samples"][3]["t_ms"] = json!(-5.0);
    let mut unscaled = stroke([0.0, 0.0], [10.0, 10.0], 1);
    unscaled["samples"][0]["scale"] = json!(0);
    let mut huge = stroke([0.0, 0.0], [10.0, 10.0], 1);
    huge["samples"] = json!(vec![json!({"t_ms":0,"x":0,"y":0,"scale":1}); fantasymapcraft_tools::scatter::MAX_SAMPLES + 1]);
    let before = hash(&s);
    for (name, params) in bad.into_iter().chain([("scatter.spray", spray), ("scatter.spray", unscaled), ("scatter.spray", huge)]) {
        let e = call(&r(), &mut s, name, params.clone()).unwrap_err().error;
        assert!(matches!(e, ToolError::BadParams { .. }), "{name} {params}: {e:?}");
    }
    let refused: Vec<(&str, Value, &str)> = vec![
        ("scatter.fill", with(&|v| v["mix"] = json!([{"slot":"terrain.volcano"}])), "volcano"),
        ("scatter.fill", with(&|v| v["mix"] = json!([{"item":"mountain-z"}])), "mountain-z"),
        ("scatter.fill", json!({"object":symbol,"mix":[{"slot":"terrain.hill"}]}), "no area"),
        ("scatter.fill", with(&|v| v["avoid"] = json!([{"object":symbol}])), "no area"),
        ("scatter.fill", with(&|v| v["spacing"] = json!(0.05)), "spacing of at least"),
        ("scatter.fill", with(&|v| v["polygon"] = json!([rect(-100_000.0, -100_000.0, 100_000.0, 100_000.0)])), "cells"),
        ("scatter.update", json!({"fill":land}), "not a fill area"),
        ("scatter.update", json!({"fill":999_999}), "does not exist"),
    ];
    for (name, params, says) in refused {
        let e = call(&r(), &mut s, name, params).unwrap_err();
        let text = e.message().english();
        assert!(text.contains(says), "{name}: {text}");
        assert_eq!(s.pending().count(), 0, "{name}: nothing staged");
    }
    assert_eq!(hash(&s), before);
}

/// Deleting a fill with its instances removes them all, in whatever order the ids come; deleting
/// an instance alone leaves a tombstone, and deleting the fill alone afterwards clears it too, in
/// the same undo step, together with all of its live instances.
#[test]
fn deleting_a_fill_with_its_instances_leaves_no_tombstone() {
    let (mut s0, _, _) = island();
    let fill = call(&r(), &mut s0, "scatter.fill", forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4)).unwrap().value["fill"].as_u64().unwrap();
    let one = *instances(&s0, fill).keys().next().unwrap();
    for ids in [json!([one, fill]), json!([fill, one])] {
        let mut s = s0.clone();
        let out = call(&r(), &mut s, "object.delete", json!({ "ids": ids })).unwrap().value;
        assert_eq!(out["tombstoned"], json!([]), "{ids}");
        assert!(s.map().unwrap().object(ObjectId::from_raw(one).unwrap()).is_none(), "{ids}: the instance is removed");
    }
    let mut s = s0;
    call(&r(), &mut s, "object.delete", json!({"ids":[one]})).unwrap();
    let live = instances(&s, fill).len() - 1;
    let tombstoned = hash(&s);
    let out = call(&r(), &mut s, "object.delete", json!({"ids":[fill]})).unwrap();
    assert_eq!(out.value["cleared"], json!([one]), "{}", out.value);
    assert!(out.notices.iter().any(|m| m.english().contains(&one.to_string())), "{:?}", out.notices);
    let map = s.map().unwrap();
    assert!(map.object(ObjectId::from_raw(one).unwrap()).is_none(), "the fill's tombstone goes with it");
    let left = map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { area: Some((a, _)), .. } if a.raw() == fill)).count();
    assert!(live > 0, "the fill had live instances too");
    assert_eq!(left, 0, "deleting the fill removes its live symbols too");
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), tombstoned, "one undo step gives the fill and its tombstone back");
}

/// A tombstone (a deleted instance of a fill) is described as one, omitted from lists, never a placed
/// symbol; it cannot be moved or swapped; deleting it clears it, so the next derivation fills its
/// place again (rule 14: all through the commands).
#[test]
fn a_tombstone_is_shown_as_one_and_deleting_it_clears_it() {
    let (mut s, _, _) = island();
    let fill = call(&r(), &mut s, "scatter.fill", forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4)).unwrap().value["fill"].as_u64().unwrap();
    let mut ids = instances(&s, fill).into_keys();
    let (gone, alive) = (ids.next().unwrap(), ids.next().unwrap());
    let slot = instances(&s, fill)[&gone].0;
    call(&r(), &mut s, "object.delete", json!({"ids":[gone]})).unwrap();
    let listed =
        call(&r(), &mut s, "object.list", json!({"core":"world.terrain", "include_children":true})).unwrap().value["objects"].as_array().unwrap().clone();
    let entry = |id: u64| listed.iter().find(|o| o["id"] == json!(id)).unwrap().clone();
    assert!(listed.iter().position(|o| o["id"] == gone) > listed.iter().position(|o| o["id"] == alive));
    let (dead, live) = (entry(gone), entry(alive));
    assert_eq!((dead["tombstone"].clone(), live["tombstone"].clone()), (json!(true), json!(false)));
    assert_ne!(dead["kind"], live["kind"], "a tombstone is not listed as a placed symbol");
    assert!(instances(&s, fill)[&gone].2.tombstone, "describing a tombstone keeps its empty slot");
    let before = hash(&s);
    for (name, params) in [("object.transform", json!({"ids":[gone],"move_by":[1,0]})), ("symbol.swap", json!({"ids":[gone],"seed":3}))] {
        let text = call(&r(), &mut s, name, params).unwrap_err().message().english();
        assert!(text.contains("tombstone") && text.contains(&gone.to_string()), "{name}: {text}");
    }
    assert_eq!(hash(&s), before);
    let out = call(&r(), &mut s, "object.delete", json!({"ids":[gone]})).unwrap();
    assert_eq!((out.value["cleared"].clone(), out.value["tombstoned"].clone()), (json!([gone]), json!([])));
    assert!(out.notices.iter().any(|m| m.english().contains(&gone.to_string())), "said: {:?}", out.notices);
    assert!(s.map().unwrap().object(ObjectId::from_raw(gone).unwrap()).is_none());
    call(&r(), &mut s, "scatter.rederive", json!({"fill":fill})).unwrap();
    assert!(instances(&s, fill).values().any(|(k, _, p)| *k == slot && !p.tombstone), "the cleared place is filled again");
}

/// Clearing a tombstone by deleting its fill reports that it went with the fill, not that
/// re-deriving the fill may place a symbol there again.
#[test]
fn deleting_a_fill_reports_its_tombstones_went_with_their_fill() {
    let (mut s, _, _) = island();
    let ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4);
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let gone = *instances(&s, fill).keys().next().unwrap();
    call(&r(), &mut s, "object.delete", json!({"ids":[gone]})).unwrap();
    let out = call(&r(), &mut s, "object.delete", json!({"ids":[fill]})).unwrap();
    assert_eq!(out.value["cleared"], json!([gone]));
    let text: Vec<String> = out.notices.iter().map(|m| m.english()).collect();
    assert!(text.iter().any(|n| n.contains("went with their fill") && n.contains(&gone.to_string())), "{text:?}");
    assert!(!text.iter().any(|n| n.contains("deriving their fill again")), "{text:?}");
}

/// One `object.delete` naming a road, a junction, a fill with a tombstone and another fill's
/// instance: the network is settled (R5 LI5a), the fill's tombstone goes with it and the instance
/// becomes a tombstone (R5 SC4), all in one undo step.
#[test]
fn deleting_a_road_a_junction_and_a_fill_together_is_one_undo_step() {
    let (mut s, _, _) = island();
    let run = |s: &mut Session, name: &str, params: Value| call(&r(), s, name, params).unwrap();
    let road = |s: &mut Session, steps: Value, ends: Value| {
        call(&r(), s, "route.draw", json!({"class":"road","steps":steps,"ends":ends})).unwrap().value["ids"]["object"].as_u64().unwrap()
    };
    let main = road(&mut s, json!([[10, 20], [150, 20]]), json!({}));
    let north = road(&mut s, json!([[50, 50], [50, 20.2]]), json!({"last":{"snap":{}}}));
    let east = road(&mut s, json!([[120, 50], [120, 20.2]]), json!({"last":{"snap":{}}}));
    let junctions =
        |s: &Session| -> Vec<u64> { s.map().unwrap().objects().iter().filter(|o| matches!(o.payload(), Payload::Junction(_))).map(|o| o.id().raw()).collect() };
    let at = |s: &Session, j: u64| match s.map().unwrap().object(ObjectId::from_raw(j).unwrap()).unwrap().payload() {
        Payload::Junction(j) => j.at,
        _ => unreachable!(),
    };
    let js = junctions(&s);
    assert_eq!(js.len(), 2, "two T joins");
    let east_junction = *js.iter().max_by_key(|&&j| at(&s, j).x).unwrap();
    let fill = run(&mut s, "scatter.fill", forest(json!([rect(110.0, 110.0, 190.0, 190.0)]), 4)).value["fill"].as_u64().unwrap();
    let other = run(&mut s, "scatter.fill", forest(json!([rect(10.0, 110.0, 50.0, 190.0)]), 5)).value["fill"].as_u64().unwrap();
    let tomb = *instances(&s, fill).keys().next().unwrap();
    run(&mut s, "object.delete", json!({"ids":[tomb]}));
    let live = *instances(&s, other).keys().next().unwrap();
    let main_steps = |s: &Session| match s.map().unwrap().object(ObjectId::from_raw(main).unwrap()).unwrap().payload() {
        Payload::Line(l) => (l.steps.clone(), l.junctions.len()),
        _ => unreachable!(),
    };
    let (steps, tags) = main_steps(&s);
    assert_eq!(tags, 2);
    let before = hash(&s);
    let out = run(&mut s, "object.delete", json!({"ids":[fill, north, east_junction, live]}));
    assert_eq!((out.value["tombstoned"].clone(), out.value["cleared"].clone()), (json!([live]), json!([tomb])), "{}", out.value);
    let map = s.map().unwrap();
    assert_eq!(map.check_network(), Ok(()), "the network invariant holds");
    assert!(junctions(&s).is_empty(), "the named junction and the one north's deletion left with one step are gone");
    assert_eq!(main_steps(&s), (steps, 0), "no step moved; every tag to a gone junction is dropped");
    assert!(map.object(ObjectId::from_raw(east).unwrap()).is_some(), "the road at the deleted junction stays");
    assert!([fill, north, tomb].iter().all(|&id| map.object(ObjectId::from_raw(id).unwrap()).is_none()));
    assert!(instances(&s, other)[&live].2.tombstone, "the other fill's instance is a tombstone");
    run(&mut s, "history.undo", json!({}));
    assert_eq!(hash(&s), before, "one undo step gives everything back");
}

/// E3.3 for every source of a seed: "try another" previewed with a seed, then kept with the stamp
/// alone, commits exactly the preview (the stamp's seed re-seeds the mix as the given one did);
/// the same for a fill and a spray.
#[test]
fn a_keep_with_only_the_stamp_commits_the_previewed_seed() {
    let (mut s0, _, _) = island();
    let fill = call(&r(), &mut s0, "scatter.fill", forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4)).unwrap().value["fill"].as_u64().unwrap();
    let edits = [
        ("scatter.update", "update", json!({"fill":fill,"seed":99})),
        ("scatter.update", "update", json!({"fill":fill,"density":0.7,"seed":98})),
        ("scatter.fill", "fill", forest(json!([rect(-60.0, -60.0, 260.0, 260.0)]), 6)),
        ("scatter.spray", "spray", stroke([10.0, 30.0], [190.0, 150.0], 6)),
    ];
    for (edit, kind, params) in edits {
        let mut s = s0.clone();
        let shown = call(&r(), &mut s, "scatter.preview", json!({ kind: params })).unwrap().value;
        let mut keep = params.clone();
        let seed = keep.as_object_mut().unwrap().remove("seed").unwrap();
        keep["stamp"] = shown["stamp"].clone();
        let made = call(&r(), &mut s, edit, keep).unwrap().value;
        assert_eq!(made["digest"], shown["digest"], "{edit} {params}: the Keep commits the preview");
        assert_eq!(shown["seed"], seed);
    }
    // The re-seeded update shows other instances than the fill had.
    let shown = call(&r(), &mut s0.clone(), "scatter.preview", json!({"update":{"fill":fill,"seed":99}})).unwrap().value;
    let same = call(&r(), &mut s0.clone(), "scatter.preview", json!({"update":{"fill":fill}})).unwrap().value;
    assert_ne!(shown["digest"], same["digest"]);
}

/// §3.4: a Keep after the fill it changes was deleted, or after the layer an edit writes to was
/// locked, is `base_changed` (the preview resolved the same request on the base it held).
#[test]
fn a_scatter_keep_after_its_target_was_deleted_or_locked_is_refused_with_base_changed() {
    let (mut s0, _, _) = island();
    let fill = call(&r(), &mut s0, "scatter.fill", forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4)).unwrap().value["fill"].as_u64().unwrap();
    let edits = [
        ("scatter.update", "update", json!({"fill":fill,"density":0.5})),
        ("scatter.rederive", "rederive", json!({"fill":fill})),
        ("scatter.fill", "fill", forest(json!([rect(0.0, 0.0, 100.0, 100.0)]), 5)),
        ("scatter.spray", "spray", stroke([10.0, 30.0], [190.0, 150.0], 5)),
    ];
    let changes: [(&str, Value); 2] = [("object.delete", json!({"ids":[fill]})), ("layer.set_locked", json!({"core":"world.terrain","on":true}))];
    for (edit, kind, params) in &edits {
        for (change, with) in &changes {
            if *change == "object.delete" && !matches!(*kind, "update" | "rederive") {
                continue;
            }
            let mut s = s0.clone();
            let shown = call(&r(), &mut s, "scatter.preview", json!({ *kind: params })).unwrap().value;
            call(&r(), &mut s, change, with.clone()).unwrap();
            let before = hash(&s);
            let mut keep = params.clone();
            keep["stamp"] = shown["stamp"].clone();
            assert_eq!(call(&r(), &mut s, edit, keep).unwrap_err().error, ToolError::BaseChanged, "{edit} after {change}");
            assert_eq!(hash(&s), before);
            assert_eq!(s.pending().count(), 0);
        }
    }
}

/// A fill that keeps off its own layer or core layer does not keep off itself: deriving it again
/// keeps what it placed.
#[test]
fn a_fill_that_avoids_its_own_layer_leaves_itself_out() {
    let (mut s0, _, _) = island();
    let layer = call(&r(), &mut s0, "layer.add", json!({"core":"world.terrain","name":"Woods"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    for avoid in [json!({"core":"world.terrain"}), json!({"layer":layer})] {
        let mut s = s0.clone();
        let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4);
        ask["layer"] = json!(layer);
        ask["avoid"] = json!([avoid]);
        let made = call(&r(), &mut s, "scatter.fill", ask).unwrap().value;
        let fill = made["fill"].as_u64().unwrap();
        assert!(made["placed"].as_u64().unwrap() > 50, "{made}");
        let before = instances(&s, fill);
        let out = call(&r(), &mut s, "scatter.rederive", json!({"fill":fill})).unwrap().value;
        assert_eq!(instances(&s, fill), before, "{avoid}: {out}");
    }
}

/// What a fill reads to keep to and off is counted before any of it is built, and refused by name
/// past its bounds: the areas of more objects than one derivation reads, or more rivers and routes
/// than it builds. Nothing is staged.
#[test]
fn source_reads_past_their_bounds_are_refused_before_any_is_built() {
    use fantasymapcraft_tools::scatter::sources::{MAX_SOURCE_AREAS, MAX_SOURCE_LINES};
    let (mut s, _, _) = island();
    let realm =
        call(&r(), &mut s, "realm.draw", json!({"name":"North","colour":"realm_1","rings":[rect(0.0, 0.0, 20.0, 20.0)]})).unwrap().value["ids"]["object"]
            .as_u64()
            .unwrap();
    let road = call(&r(), &mut s, "route.draw", json!({"class":"road","steps":[[1,1],[9,9]]})).unwrap().value["ids"]["object"].as_u64().unwrap();
    // Copies, one past each bound, written straight into the map.
    let copies = |s: &Session, of: u64, core: CoreKind, count: usize| {
        let mut map = s.map().unwrap().clone();
        let content = map.object(ObjectId::from_raw(of).unwrap()).unwrap().content().clone();
        let mut bk = Bookkeeping::default();
        bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
        for _ in 1..count {
            map = map.with_new_object(core, None, content.clone(), &mut bk).unwrap().0;
        }
        reopened(map)
    };
    for (mut s, core, count) in [
        (copies(&s, realm, CoreKind::WorldRealms, MAX_SOURCE_AREAS + 1), "world.realms", MAX_SOURCE_AREAS + 1),
        (copies(&s, road, CoreKind::WorldPlaces, MAX_SOURCE_LINES + 1), "world.places", MAX_SOURCE_LINES + 1),
    ] {
        let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4);
        ask["keep_on_land"] = json!(false);
        ask["avoid"] = json!([{ "core": core }]);
        let before = hash(&s);
        for (name, params) in [("scatter.preview", json!({"fill": ask})), ("scatter.fill", ask.clone())] {
            let text = call(&r(), &mut s, name, params).unwrap_err().message().english();
            assert!(text.contains(&count.to_string()), "{core} {name}: {text}");
            assert_eq!(s.pending().count(), 0);
        }
        assert_eq!(hash(&s), before);
    }
}

/// An update that would keep to and off more sources than a fill keeps (what it keeps and what is
/// given, together) is refused by the command, naming the fill, before the document sees it.
#[test]
fn an_update_past_the_sources_a_fill_keeps_is_refused_by_name() {
    use fantasymapcraft_tools::scatter::MAX_SOURCES;
    let (mut s, _, _) = island();
    let layers: Vec<Value> = (0..MAX_SOURCES)
        .map(|i| {
            let id = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":format!("Layer {i}")})).unwrap().value["ids"]["layer"].clone();
            json!({ "layer": id })
        })
        .collect();
    let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4);
    ask["avoid"] = json!(layers);
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let before = hash(&s);
    let text = call(&r(), &mut s, "scatter.update", json!({"fill":fill,"bound":layers})).unwrap_err().message().english();
    assert!(text.contains(&format!("Fill {fill}")) && text.contains("avoid") && text.contains("bound"), "{text}");
    assert_eq!(hash(&s), before);
    assert_eq!(s.pending().count(), 0);
}

/// No edit leaves a fill holding more instances than it can be derived again with: an update whose
/// fresh symbols and those kept by hand would pass the bound is refused by name, previewed or kept.
#[test]
fn an_update_that_would_hold_more_than_a_fill_rederives_is_refused() {
    use fantasymapcraft_tools::scatter::MAX_PLACED;
    let (mut s, _, _) = island();
    let dense = |rings: Value| {
        let mut ask = forest(rings, 4);
        ask["keep_on_land"] = json!(false);
        ask["spacing"] = json!(4);
        ask
    };
    // Switched off: a fill that adapts re-arranges around each hand move as it is made (R5 AD1c),
    // and this test is about the bound on what an update keeps.
    let mut frozen = dense(json!([rect(0.0, 0.0, 300.0, 300.0)]));
    frozen["adapts"] = json!(false);
    let fill = call(&r(), &mut s, "scatter.fill", frozen).unwrap().value["fill"].as_u64().unwrap();
    // A far area the fill would fill afresh, just within the bound on its own.
    let far = json!([rect(-1000.0, -1000.0, -340.0, -340.0)]);
    let fresh = call(&r(), &mut s, "scatter.preview", json!({"fill": dense(far.clone())})).unwrap().value["placed"].as_u64().unwrap() as usize;
    assert!(fresh <= MAX_PLACED, "{fresh}");
    // Enough instances moved by hand that, kept where they are, they take it past.
    let moved: Vec<u64> = instances(&s, fill).into_keys().take(MAX_PLACED + 1 - fresh).collect();
    assert_eq!(moved.len(), MAX_PLACED + 1 - fresh, "the fill has enough instances to move");
    for chunk in moved.chunks(1024) {
        call(&r(), &mut s, "object.transform", json!({"ids":chunk,"move_by":[0.5,0]})).unwrap();
    }
    let before = hash(&s);
    let ask = json!({"fill":fill,"polygon":far});
    for (name, params) in [("scatter.preview", json!({"update": ask})), ("scatter.update", ask.clone())] {
        let text = call(&r(), &mut s, name, params).unwrap_err().message().english();
        assert!(text.contains(&format!("Fill {fill}")) && text.contains(&(MAX_PLACED + 1).to_string()), "{name}: {text}");
        assert_eq!(s.pending().count(), 0);
    }
    assert_eq!(hash(&s), before);
}

/// A City map's fill given no shapes to keep off leaves the streets clear, and the areas filled in
/// the layers above; its own layer does not stop it, named or not (one that names none goes to
/// Buildings).
#[test]
fn a_city_maps_fill_keeps_off_streets_and_other_layers_areas() {
    let r = r();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"city","seed":4})).unwrap();
    let fill = |core: Option<&str>, avoid: Option<Value>| {
        let mut fill = json!({"polygon":[rect(-400.0, -400.0, 400.0, 400.0)],"mix":[{"slot":"town.tree"}],"seed":9});
        if let Some(core) = core {
            fill["core"] = json!(core);
        }
        if let Some(avoid) = avoid {
            fill["avoid"] = avoid;
        }
        fill
    };
    let preview = |s: &mut Session, fill: Value| listed(&call(&r, s, "scatter.preview", json!({ "fill": fill, "instances": true })).unwrap().value);
    let ground = Some("city.ground");
    let open = preview(&mut s, fill(ground, None));
    call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[-400, 0], [400, 0]]})).unwrap();
    let beside = preview(&mut s, fill(ground, None));
    assert!(!beside.is_empty() && beside.len() < open.len(), "the street takes room");
    assert!(beside.iter().all(|i| (i.2 as f64 / 1024.0).abs() > 3.0), "none on the street");
    assert_eq!(preview(&mut s, fill(ground, Some(json!([])))), open, "asked to keep off nothing, it keeps off nothing");

    let unnamed = preview(&mut s, fill(None, None));
    call(&r, &mut s, "scatter.fill", fill(None, None)).unwrap();
    assert_eq!(preview(&mut s, fill(None, None)), unnamed, "a second fill of Buildings is not stopped by the first");
    let shown = call(&r, &mut s, "scatter.preview", json!({ "fill": fill(ground, None), "instances": true })).unwrap().value;
    assert_eq!(shown["placed"], 0, "Buildings' area is kept clear");
}

#[test]
fn new_fills_require_area_slots_but_stored_fills_can_be_derived_again() {
    use fantasymapcraft_doc::{MixItem, ObjectContent, SymbolChoice};
    use fantasymapcraft_pack::SlotId;
    use fantasymapcraft_tools::symbol::slot_ref;

    let mut s = symbol_session().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 5);
    ask["keep_on_land"] = json!(false);
    let before = hash(&s);
    for choice in [json!({"slot":"landmark.castle"}), json!({"item":"castle.1", "pack":"world-parchment"})] {
        ask["mix"] = json!([choice]);
        for (command, params) in [("scatter.fill", ask.clone()), ("scatter.preview", json!({"fill":ask}))] {
            let error = call(&r(), &mut s, command, params).unwrap_err().message().english();
            assert!(error.contains("landmark.castle") && error.contains("not declared for filling areas"), "{error}");
            assert_eq!(hash(&s), before, "a refused fill changes nothing");
        }
    }
    ask["mix"] = json!([{"slot":"tree.broadleaf"}]);
    let made = call(&r(), &mut s, "scatter.fill", ask).unwrap().value;
    assert!(made["placed"].as_u64().unwrap() > 0);
    let fill = made["fill"].as_u64().unwrap();
    let mut old = area(&s, fill);
    old.mix = vec![MixItem {
        symbol: SymbolChoice::Slot { slot: slot_ref(&SlotId::new("landmark.castle").unwrap()).unwrap(), variant_seed: fantasymapcraft_base::Seed(5) },
        style: Default::default(),
        weight: 1,
    }];
    old.settled = None;
    let map = s.map().unwrap();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let (map, legacy) = map.with_new_object(CoreKind::WorldTerrain, None, ObjectContent::new("Legacy castles", Payload::FillArea(old)), &mut bk).unwrap();
    let mut s = reopened(map).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    let out = call(&r(), &mut s, "scatter.rederive", json!({"fill":legacy.raw()})).unwrap().value;
    assert!(!instances(&s, legacy.raw()).is_empty(), "{out}");
    call(&r(), &mut s, "scatter.update", json!({"fill":legacy.raw(), "density":0.5})).unwrap();
}

/// D179: the UI and both automation hosts use these same commands and query names.
#[test]
fn two_fills_are_named_and_hiding_or_deleting_one_keeps_the_other() {
    let mut s = symbol_session();
    let mut fills = Vec::new();
    for (x, slot) in [(0.0, "terrain.hill"), (120.0, "terrain.mountain")] {
        let out = call(
            &r(),
            &mut s,
            "scatter.fill",
            json!({
                "polygon":[rect(x,0.0,x+80.0,80.0)], "mix":[{"slot":slot}],
                "spacing":20, "keep_on_land":false, "avoid":[], "seed":3
            }),
        )
        .unwrap();
        fills.push(out.value["fill"].as_u64().unwrap());
    }
    let (a, b) = (fills[0], fills[1]);
    let original = instances(&s, a);
    let other = instances(&s, b);
    assert!(!original.is_empty() && !other.is_empty());
    let listed = call(&r(), &mut s, "object.list", json!({"core":"world.terrain"})).unwrap().value;
    let rows = listed["objects"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "one object row per fill: {listed}");
    for (fill, slot) in [(a, "terrain.hill"), (b, "terrain.mountain")] {
        let row = rows.iter().find(|r| r["id"] == fill).unwrap();
        assert_eq!(row["name"], fantasymapcraft_tools::object::slot_label(slot));
        assert!(!row["children"].as_array().unwrap().is_empty());
        assert_eq!(call(&r(), &mut s, "object.describe", json!({"id":fill})).unwrap().value["name"], row["name"]);
    }
    let picture = |s: &mut Session, x: f64| {
        call(&r(), s, "render.preview", json!({"area":{"x0":x,"y0":0,"x1":x+80.0,"y1":80},"max_side":128})).unwrap().image.unwrap().rgba().to_vec()
    };
    let (shown_a, shown_b) = (picture(&mut s, 0.0), picture(&mut s, 120.0));
    let before = hash(&s);
    call(&r(), &mut s, "scatter.update", json!({"fill":a,"visible":false})).unwrap();
    assert_ne!(picture(&mut s, 0.0), shown_a, "the hidden fill is no longer drawn");
    assert_eq!(picture(&mut s, 120.0), shown_b, "the other fill draws exactly as before");
    assert!(area(&s, a).hidden && !area(&s, b).hidden);
    assert_eq!(instances(&s, a), original, "hiding retains every placement");
    assert_eq!(instances(&s, b), other);
    assert_ne!(hash(&s), before, "visibility is content");
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    call(&r(), &mut s, "object.rename", json!({"id":a,"name":"North woods"})).unwrap();
    assert_eq!(call(&r(), &mut s, "object.describe", json!({"id":a})).unwrap().value["name"], "North woods");
    call(&r(), &mut s, "object.set_locked", json!({"ids":[a],"locked":true})).unwrap();
    let child = *original.keys().next().unwrap();
    assert!(call(&r(), &mut s, "object.delete", json!({"ids":[child]})).is_err(), "a locked fill protects its symbols");
    assert!(call(&r(), &mut s, "scatter.update", json!({"fill":a,"visible":false})).is_err());
    call(&r(), &mut s, "object.set_locked", json!({"ids":[a],"locked":false})).unwrap();
    let before_delete = hash(&s);
    call(&r(), &mut s, "object.delete", json!({"ids":[a]})).unwrap();
    assert!(instances(&s, a).is_empty());
    assert_eq!(instances(&s, b), other);
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before_delete, "one undo restores the fill and its symbols");
}

/// Loaded fills can retain hand-edited instances, so exercise the full instance cap without
/// depending on a particular random lattice population. Keep every stored field, not just a recipe.
#[test]
fn a_fill_at_the_instance_cap_deletes_undoes_and_redoes() {
    use fantasymapcraft_tools::scatter::MAX_PLACED;
    let mut s = symbol_session();
    let fill = call(
        &r(),
        &mut s,
        "scatter.fill",
        json!({
            "polygon":[rect(0.0,0.0,20.0,20.0)], "mix":[{"slot":"terrain.hill"}],
            "spacing":8,"keep_on_land":false,"adapts":false,"seed":4
        }),
    )
    .unwrap()
    .value["fill"]
        .as_u64()
        .unwrap();
    let existing = instances(&s, fill);
    let template = s.map().unwrap().object(ObjectId::from_raw(*existing.keys().next().unwrap()).unwrap()).unwrap().content().clone();
    let extra = (existing.len()..MAX_PLACED)
        .map(|i| {
            let mut content = template.clone();
            content.name = format!("Hand named {i}");
            if let Payload::Instance { area, placement, .. } = &mut content.payload {
                *area = Some((ObjectId::from_raw(fill).unwrap(), SlotKey { cell: [i as i32, 0], ordinal: 0 }));
                placement.pinned = true;
                placement.moved = true;
            }
            content
        })
        .collect();
    let map = s.map().unwrap();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let (map, _) = map.with_new_objects(CoreKind::WorldTerrain, None, extra, &mut bk).unwrap();
    let mut s = reopened(map);
    let fs = fantasymapcraft_testkit::memfs::MemFs::new();
    s.attach(crate::durability::owned(&fs), crate::durability::options()).unwrap();
    let before = hash(&s);
    let set = instances(&s, fill);
    assert_eq!(set.len(), MAX_PLACED);
    call(&r(), &mut s, "object.delete", json!({"ids":[fill]})).unwrap();
    assert!(instances(&s, fill).is_empty());
    let deleted = hash(&s);
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(instances(&s, fill), set);
    assert_eq!(hash(&s), before, "names and all other stored content return too");
    call(&r(), &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), deleted);
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(crate::durability::owned(&fs), None, crate::durability::options()).unwrap();
    assert_eq!(hash(&recovered), before);
    assert_eq!(instances(&recovered, fill), set);
}

#[test]
fn a_locked_child_refuses_deleting_its_fill_by_name_without_changes() {
    let (mut s, _, _) = island();
    let fill = call(&r(), &mut s, "scatter.fill", forest(json!([rect(110.0, 110.0, 190.0, 190.0)]), 4)).unwrap().value["fill"].as_u64().unwrap();
    let child = *instances(&s, fill).keys().next().unwrap();
    call(&r(), &mut s, "object.rename", json!({"id":fill,"name":"My forest"})).unwrap();
    call(&r(), &mut s, "object.set_locked", json!({"ids":[child],"locked":true})).unwrap();
    let before = hash(&s);
    let message = call(&r(), &mut s, "object.delete", json!({"ids":[fill]})).unwrap_err().message().english();
    assert!(message.contains("My forest") && message.contains(&fill.to_string()) && message.contains("one of its symbols is locked"), "{message}");
    assert_eq!(hash(&s), before);
    assert_eq!(s.pending().count(), 0);
}

#[test]
fn a_fill_with_many_slots_has_a_short_derived_name_until_renamed() {
    let mut s = symbol_session();
    let fill = call(
        &r(),
        &mut s,
        "scatter.fill",
        json!({
            "polygon":[rect(0.0,0.0,80.0,80.0)],
            "mix":[{"slot":"terrain.hill"},{"slot":"terrain.mountain"}],
            "spacing":20,"keep_on_land":false,"seed":3
        }),
    )
    .unwrap()
    .value["fill"]
        .as_u64()
        .unwrap();
    let map = s.map().unwrap();
    let id = ObjectId::from_raw(fill).unwrap();
    let mut content = map.object(id).unwrap().content().clone();
    if let Payload::FillArea(area) = &mut content.payload {
        let mut mix = serde_json::to_value(&area.mix[0]).unwrap();
        let mut items = Vec::new();
        for suffix in ["mountains", "conifers", "deciduous", "hills", "swamps"] {
            // Legacy slots need not be present in the loaded pack to have a row name.
            mix["symbol"]["slot"]["slot"] = json!(format!("terrain.{suffix}"));
            items.push(serde_json::from_value(mix.clone()).unwrap());
        }
        area.mix = items;
    }
    let map = map.with_object(id, content, &mut Bookkeeping::default()).unwrap();
    let mut s = reopened(map);
    let name = call(&r(), &mut s, "object.describe", json!({"id":fill})).unwrap().value["name"].as_str().unwrap().to_owned();
    assert!(name.ends_with('…') && name.chars().count() <= 33, "{name}");
    call(&r(), &mut s, "object.rename", json!({"id":fill,"name":"The full name I chose for my forest of many kinds"})).unwrap();
    assert_eq!(call(&r(), &mut s, "object.describe", json!({"id":fill})).unwrap().value["name"], "The full name I chose for my forest of many kinds");
}

#[test]
fn a_fill_refused_by_a_lower_history_limit_names_the_cause_and_changes_nothing() {
    let (mut s, _, _) = island();
    let fill = call(&r(), &mut s, "scatter.fill", forest(json!([rect(110.0, 110.0, 190.0, 190.0)]), 4)).unwrap().value["fill"].as_u64().unwrap();
    let before = s.map().unwrap().clone();
    let mut after = before.clone();
    for raw in instances(&s, fill).into_keys().chain(std::iter::once(fill)) {
        after = after.without_object(ObjectId::from_raw(raw).unwrap()).unwrap();
    }
    let mut cost = fantasymapcraft_engine::EditCost::new();
    for patch in fantasymapcraft_format::diff(&after, &before).unwrap() {
        cost.add(&patch);
    }
    let mut s = reopened(before).with_edit_limit(cost.bytes() - 1).unwrap();
    let before = hash(&s);
    let error = call(&r(), &mut s, "object.delete", json!({"ids":[fill]})).unwrap_err().message().english();
    assert!(error.contains("This fill has too many symbols to keep for undo") && error.contains("history limit"), "{error}");
    assert_eq!(hash(&s), before);
    assert_eq!(s.pending().count(), 0);
}

#[test]
fn important_fill_children_follow_overrides_recency_and_reset() {
    let (mut s, _, _) = island();
    let r = r();
    let fill = call(&r, &mut s, "scatter.fill", forest(json!([rect(10.0, 10.0, 50.0, 50.0)]), 7)).unwrap().value["fill"].as_u64().unwrap();
    let children = |s: &mut Session| {
        let v = call(&r, s, "object.list", json!({})).unwrap().value;
        v["objects"].as_array().unwrap().iter().find(|o| o["id"] == fill).unwrap()["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    let original_hash = hash(&s);
    let original = children(&mut s);
    assert!(original.len() > 3);
    let a = original[original.len() - 1];
    let b = original[original.len() - 2];
    for id in [b, a] {
        call(&r, &mut s, "object.transform", json!({"ids":[id],"scale_by":2})).unwrap();
    }
    let sorted = children(&mut s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_ne!(children(&mut s), sorted);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(children(&mut s), sorted, "redo restores recency");
    assert!(sorted.iter().position(|v| *v == a) < sorted.iter().position(|v| *v == b));
    assert!(sorted.iter().position(|v| *v == b) < sorted.iter().position(|v| *v == original[0]));
    let bytes = serde_json::to_vec(s.map().unwrap()).unwrap();
    let loaded = serde_json::from_slice::<LoadedMap>(&bytes).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    let mut back = reopened(loaded);
    let reset_recency = children(&mut back);
    assert!(reset_recency.iter().position(|v| *v == b) < reset_recency.iter().position(|v| *v == a), "reopen forgets recency and keeps specialisation");
    assert_eq!(
        sorted.iter().copied().filter(|v| *v != a && *v != b).collect::<Vec<_>>(),
        original.iter().copied().filter(|v| *v != a && *v != b).collect::<Vec<_>>()
    );
    call(&r, &mut s, "object.move", json!({"ids":[a],"offset":[1,0]})).unwrap();
    assert_eq!(children(&mut s)[0], a);
    call(&r, &mut s, "object.transform", json!({"ids":[b],"scale_by":2})).unwrap();
    assert_eq!(children(&mut s)[0], a, "two properties outweigh a later edit of one");
    // Undo until the exact original document is restored, refusing to loop without history.
    while hash(&s) != original_hash {
        assert!(s.history().undo_steps().next().is_some());
        call(&r, &mut s, "history.undo", json!({})).unwrap();
    }
    assert_eq!(children(&mut s), original);
    call(&r, &mut s, "object.transform", json!({"ids":[a],"scale_by":2})).unwrap();
    assert_eq!(children(&mut s)[0], a);
    call(&r, &mut s, "scatter.release", json!({"fill":fill,"instances":[a]})).unwrap();
    assert_eq!(children(&mut s), original, "releasing overrides restores the generic order");
    call(&r, &mut s, "object.delete", json!({"ids":[a]})).unwrap();
    assert!(!children(&mut s).contains(&a));
    let listed = call(&r, &mut s, "object.list", json!({"include_children":true})).unwrap().value;
    assert!(listed["objects"].as_array().unwrap().iter().any(|o| o["id"] == a && o["tombstone"] == true));
}

/// D181 with SC5: a fill's symbol given its own colour is hand-changed, so it is listed first among
/// the fill's children, like one moved or scaled; resetting its colours gives the generic order back.
#[test]
fn a_recoloured_fill_child_is_listed_first_until_its_colours_are_reset() {
    let (mut s, _, _) = island();
    let r = r();
    let fill = call(&r, &mut s, "scatter.fill", forest(json!([rect(10.0, 10.0, 50.0, 50.0)]), 7)).unwrap().value["fill"].as_u64().unwrap();
    let children = |s: &mut Session| {
        let v = call(&r, s, "object.list", json!({})).unwrap().value;
        v["objects"].as_array().unwrap().iter().find(|o| o["id"] == fill).unwrap()["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    let original = children(&mut s);
    assert!(original.len() > 3);
    let last = original[original.len() - 1];
    let role = super::symbol::roles(&s, last)[0].role;
    call(&r, &mut s, "object.restyle", json!({"ids":[last],"role":role.as_str(),"colour":"#802020"})).unwrap();
    assert_eq!(children(&mut s)[0], last, "a recoloured child is listed first");
    call(&r, &mut s, "object.restyle", json!({"ids":[last],"reset":true})).unwrap();
    assert_eq!(children(&mut s), original, "resetting its colours restores the generic order");
}

#[test]
fn grouped_fill_lists_ordered_children_with_include_children() {
    let (mut s, _, _) = island();
    let r = r();
    let group = call(&r, &mut s, "layer.add", json!({"core":"world.terrain","name":"Forest","group":true})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let layer = call(&r, &mut s, "layer.add", json!({"core":"world.terrain","name":"Trees","parent":group})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let mut params = forest(json!([rect(10.0, 10.0, 50.0, 50.0)]), 7);
    params["layer"] = json!(layer);
    let fill = call(&r, &mut s, "scatter.fill", params).unwrap().value["fill"].as_u64().unwrap();
    let ids: Vec<_> = instances(&s, fill).into_keys().collect();
    let edited = ids[0];
    call(&r, &mut s, "object.transform", json!({"ids":[edited],"scale_by":2})).unwrap();
    let listed = call(&r, &mut s, "object.list", json!({"include_children":true})).unwrap().value;
    let objects = listed["objects"].as_array().unwrap();
    let children = objects.iter().find(|o| o["id"] == fill).unwrap()["children"].as_array().unwrap();
    assert_eq!(children[0], edited);
    let individual: Vec<_> = objects.iter().filter(|o| ids.contains(&o["id"].as_u64().unwrap())).map(|o| o["id"].clone()).collect();
    assert_eq!(&individual, children);
    assert_eq!(individual.len(), ids.len());
}

/// `symbol.used` (R5 V5a) counts what the map shows of each slot: placed symbols, a fill's
/// included and its emptied places not, and the fills naming the slot; a slot never placed is not
/// listed.
#[test]
fn symbol_used_counts_placed_and_filled_symbols_but_not_emptied_places() {
    let (mut s, land, _) = island();
    let ask = json!({"object": land, "mix": [{"slot":"terrain.mountain"}], "spacing": 8, "seed": 2});
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    call(&r(), &mut s, "symbol.place", json!({"slot":"settlement.town","x":20,"y":20,"core":"world.places"})).unwrap();
    let used = |s: &mut Session, slot: &str| {
        let value = call(&r(), s, "symbol.used", json!({})).unwrap().value;
        value["slots"].as_array().unwrap().iter().find(|e| e["slot"] == slot).map(|e| (e["placed"].as_u64().unwrap(), e["fills"].as_u64().unwrap()))
    };
    let filled = instances(&s, fill);
    assert!(filled.len() > 1, "the fill placed symbols");
    assert_eq!(used(&mut s, "terrain.mountain"), Some((filled.len() as u64, 1)), "every symbol of the fill counts, and the fill once");
    assert_eq!(used(&mut s, "settlement.town"), Some((1, 0)));
    assert_eq!(used(&mut s, "terrain.hill"), None, "a slot nothing shows is not listed");
    let emptied = *filled.keys().next().unwrap();
    call(&r(), &mut s, "object.delete", json!({"ids":[emptied]})).unwrap();
    assert_eq!(used(&mut s, "terrain.mountain"), Some((filled.len() as u64 - 1, 1)), "an emptied place is not a placed symbol");
}

/// `symbol.used` (R5 V5a): a slot and a pinned symbol no loaded pack has are drawn as
/// placeholders, so they are counted as unresolved and under no slot.
#[test]
fn symbol_used_counts_a_missing_slot_and_a_missing_pinned_symbol_as_unresolved() {
    let mut s = symbol_session();
    call(&r(), &mut s, "symbol.place", json!({"slot":"terrain.mountain","x":5,"y":5})).unwrap();
    call(&r(), &mut s, "symbol.place", json!({"item":"town","pack":"dev-world","x":9,"y":9})).unwrap();
    let loaded = call(&r(), &mut s, "symbol.used", json!({})).unwrap().value;
    assert_eq!(loaded["unresolved"], 0, "{loaded}");
    assert_eq!(loaded["slots"].as_array().unwrap().len(), 2, "{loaded}");
    // The same map without dev-world, which holds both.
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut bare = Session::with_map(s.map().unwrap().clone(), Some(look)).unwrap().with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()]);
    let out = call(&r(), &mut bare, "symbol.used", json!({})).unwrap();
    assert_eq!(out.value["unresolved"], 2, "{}", out.value);
    assert!(out.value["slots"].as_array().unwrap().is_empty(), "no slot counts what no pack has: {}", out.value);
    assert!(!out.notices.is_empty(), "the unresolved references are said");
}

/// #653: one sample and a stationary hold mean the same disc through both commands.
#[test]
fn a_one_sample_spray_previews_and_commits_a_disc() {
    for count in [1, 3] {
        let (mut s, _, _) = island();
        let samples: Vec<Value> = (0..count).map(|i| json!({"t_ms": i * 10, "x": 30, "y": 30, "scale": 1})).collect();
        let ask = json!({"device":"mouse", "samples": samples, "mix":[{"slot":"terrain.mountain"}], "spacing": 100, "half_width": 6, "keep_on_land": true, "seed": 7});
        let shown = call(&r(), &mut s, "scatter.preview", json!({"spray": ask, "instances": true})).unwrap().value;
        assert!(shown["placed"].as_u64().unwrap() > 0);
        let made = call(&r(), &mut s, "scatter.spray", keep(&ask, &shown)).unwrap().value;
        assert_eq!(made["digest"], shown["digest"]);
        for raw in made["instances"].as_array().unwrap() {
            let Payload::Instance { xform, .. } = s.map().unwrap().object(ObjectId::from_raw(raw.as_u64().unwrap()).unwrap()).unwrap().payload() else {
                panic!()
            };
            let [x, y] = mu(xform);
            assert!((x - 30.0) * (x - 30.0) + (y - 30.0) * (y - 30.0) <= 36.0);
        }
    }
}

/// `weights` changes how often each symbol of a fill is picked and nothing else of its mix: a symbol pinned to one version of
/// a pack stays that version's beside a newer one, which naming the mix again would take.
#[test]
fn weights_change_how_often_and_leave_the_symbols() {
    let mountain = include_str!("../../packs/dev-world/symbols/mountain-a.toml");
    let winter = |version| crate::look::winter_with(version, "#eeeeee", mountain);
    let (s, _, _) = island();
    let on = |map: Map, versions: &[u32]| {
        let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
        Session::with_map(map, None).unwrap().with_look(look).with_packs(packs().into_iter().chain(versions.iter().map(|v| winter(*v))))
    };
    let mix_of = |s: &Session, fill: u64| match s.map().unwrap().object(ObjectId::from_raw(fill).unwrap()).unwrap().payload() {
        Payload::FillArea(f) => f.mix.clone(),
        _ => panic!("a fill"),
    };
    let of = |s: &Session, fill: u64, first: bool| {
        let mix = mix_of(s, fill);
        let pinned = |c: &SymbolChoice| matches!(c, SymbolChoice::Pinned { .. });
        let all: Vec<SymbolChoice> = instances(s, fill)
            .keys()
            .map(|id| match s.map().unwrap().object(ObjectId::from_raw(*id).unwrap()).unwrap().payload() {
                Payload::Instance { choice, .. } => choice.clone(),
                _ => panic!("an instance"),
            })
            .collect();
        all.iter().filter(|c| pinned(c) == pinned(&mix[usize::from(!first)].symbol)).count()
    };
    let mut s = on(s.map().unwrap().clone(), &[1]);
    let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4);
    let mix = json!([{"item":"mountain-a","pack":"winter"},{"slot":"terrain.hill"}]);
    ask["mix"] = mix.clone();
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let mut s = on(s.map().unwrap().clone(), &[1, 2]);
    let before = mix_of(&s, fill);
    call(&r(), &mut s, "scatter.update", json!({"fill":fill,"weights":[1, 9]})).unwrap();
    let after = mix_of(&s, fill);
    assert_eq!(after.iter().map(|m| m.weight).collect::<Vec<_>>(), [1, 9]);
    assert_eq!(after.iter().map(|m| &m.symbol).collect::<Vec<_>>(), before.iter().map(|m| &m.symbol).collect::<Vec<_>>());
    assert!(of(&s, fill, false) > 4 * of(&s, fill, true), "{} and {}", of(&s, fill, true), of(&s, fill, false));
    let e = call(&r(), &mut s, "scatter.update", json!({"fill":fill,"weights":[1]})).unwrap_err();
    assert!(e.message().english().contains("2 symbols"), "{}", e.message().english());
    call(&r(), &mut s, "scatter.update", json!({"fill":fill,"mix":mix})).unwrap();
    assert_ne!(mix_of(&s, fill)[0].symbol, before[0].symbol, "the mix named again takes the newest version");
}

/// D272: a large fill's row in object.list counts its children and lists only the first of their ids, so the list stays
/// readable; `include_children` lists every one.
#[test]
fn a_large_fills_row_counts_its_children_and_lists_the_first() {
    let (mut s, _, _) = island();
    let r = r();
    let mut dense = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 7);
    dense["spacing"] = json!(2);
    let fill = call(&r, &mut s, "scatter.fill", dense).unwrap().value["fill"].as_u64().unwrap();
    let row = |s: &mut Session, all: bool| {
        let v = call(&r, s, "object.list", json!({"include_children": all})).unwrap().value;
        v["objects"].as_array().unwrap().iter().find(|o| o["id"] == fill).unwrap().clone()
    };
    let (short, long) = (row(&mut s, false), row(&mut s, true));
    let count = short["child_count"].as_u64().unwrap() as usize;
    let (listed, every) = (short["children"].as_array().unwrap(), long["children"].as_array().unwrap());
    assert!(listed.len() < count && every.len() == count, "{} of {count}, {} with include_children", listed.len(), every.len());
    assert_eq!(listed[..], every[..listed.len()]);
}

/// A symbol of a fill: the slot shown, the colours of its own by role, and whether those are by hand.
type Worn = (String, Vec<(String, [u8; 4])>, bool);

/// The symbols of fill `fill`, by id.
fn worn(s: &Session, fill: u64) -> BTreeMap<u64, Worn> {
    let fill = ObjectId::from_raw(fill).unwrap();
    let of = |o: &fantasymapcraft_doc::Object| match o.payload() {
        Payload::Instance { area: Some((a, _)), choice: SymbolChoice::Slot { slot, .. }, placement, .. } if *a == fill => {
            let colours = o.content().style.colours.iter().map(|c| (c.role.as_str().to_owned(), c.rgba)).collect();
            Some((o.id().raw(), (slot.as_str().to_owned(), colours, placement.coloured)))
        }
        _ => None,
    };
    s.map().unwrap().objects().iter().filter_map(|o| of(o)).collect()
}

const HILL: &str = "terrain.hill";

/// Mountains and hills, the hills in `colour` for `role` where one is given.
fn mix_in(role: &str, colour: Option<&str>) -> Value {
    let mut hill = json!({ "slot": HILL });
    if let Some(colour) = colour {
        hill["colours"] = json!({ role: colour });
    }
    json!([{ "slot": "terrain.mountain", "weight": 2 }, hill])
}

/// A fill of [`mix_in`], and the role.
fn coloured_fill(s: &mut Session, rings: Value, colour: Option<&str>) -> (u64, String) {
    let mut ask = forest(rings, 7);
    let plain = call(&r(), s, "scatter.fill", ask.clone()).unwrap().value["fill"].as_u64().unwrap();
    let hill = *worn(s, plain).iter().find(|(_, w)| w.0 == HILL).unwrap().0;
    let role = crate::symbol::roles(s, hill)[0].role.as_str().to_owned();
    call(&r(), s, "history.undo", json!({})).unwrap();
    ask["mix"] = mix_in(&role, colour);
    (call(&r(), s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap(), role)
}

/// The hills wear `rgb`, or nothing, and no mountain wears any colour, but for `by_hand`.
fn hills_wear(s: &Session, fill: u64, rgb: Option<[u8; 3]>, by_hand: &[u64]) {
    let worn = worn(s, fill);
    assert!(worn.values().any(|w| w.0 == HILL) && worn.values().any(|w| w.0 != HILL));
    for (id, (slot, colours, hand)) in worn.iter().filter(|(id, _)| !by_hand.contains(id)) {
        let wants: Vec<[u8; 4]> = rgb.filter(|_| slot == HILL).map(|[r, g, b]| [r, g, b, 255]).into_iter().collect();
        assert_eq!((colours.iter().map(|c| c.1).collect::<Vec<_>>(), *hand), (wants, false), "{slot} {id}");
    }
}

/// A symbol of a fill's mix has colours of its own, which each of that symbol wears and no other. One coloured by hand, or put
/// back to the look's colours, keeps that whatever the mix becomes; the others follow it, in place, until all are released.
#[test]
fn a_mixs_colours_are_worn_by_its_symbols_but_those_coloured_by_hand() {
    let (mut s, _, _) = island();
    let (fill, role) = coloured_fill(&mut s, json!([rect(-60.0, -60.0, 260.0, 260.0)]), None);
    hills_wear(&s, fill, None, &[]);
    let hills: Vec<u64> = worn(&s, fill).into_iter().filter(|(_, w)| w.0 == HILL).map(|(id, _)| id).collect();
    let [first, second, third, ..] = hills[..] else { panic!("{hills:?}") };
    let stood = instances(&s, fill);
    let mut hashes = vec![hash(&s)];
    let mut run = |s: &mut Session, name: &str, params: Value| {
        let out = call(&r(), s, name, params).unwrap();
        hashes.push(hash(s));
        out.value
    };
    // By hand while the mix has none: no flag is needed, and the map is what it was before mixes had colours.
    run(&mut s, "object.restyle", json!({ "ids": [first], "role": role, "colour": "#102030" }));
    assert!(!worn(&s, fill)[&first].2);
    run(&mut s, "scatter.update", json!({ "fill": fill, "mix": mix_in(&role, Some("#8a3b2a")) }));
    hills_wear(&s, fill, Some([0x8a, 0x3b, 0x2a]), &[first]);
    let places =
        |all: &BTreeMap<u64, (SlotKey, Xform, PlacementOverrides)>| all.iter().map(|(id, (slot, x, _))| (*id, (*slot, *x))).collect::<BTreeMap<_, _>>();
    assert_eq!(places(&instances(&s, fill)), places(&stood), "colours move nothing");
    run(&mut s, "object.restyle", json!({ "ids": [second], "reset": true }));
    run(&mut s, "object.restyle", json!({ "ids": [third], "role": role, "colour": "#8a3b2a" }));
    let by_hand = [first, second, third];
    let own = |s: &Session| by_hand.map(|id| worn(s, fill)[&id].1.iter().map(|c| c.1).collect::<Vec<_>>());
    let kept = [vec![[0x10, 0x20, 0x30, 255]], vec![], vec![[0x8a, 0x3b, 0x2a, 255]]];
    assert_eq!(own(&s), kept);
    run(&mut s, "scatter.update", json!({ "fill": fill, "mix": mix_in(&role, Some("#2a6b3a")) }));
    hills_wear(&s, fill, Some([0x2a, 0x6b, 0x3a]), &by_hand);
    assert_eq!(own(&s), kept, "by hand, so kept");
    // Weights alone keep the mix's colours, and a symbol another takes the place of takes its colours.
    run(&mut s, "scatter.update", json!({ "fill": fill, "weights": [1, 3] }));
    hills_wear(&s, fill, Some([0x2a, 0x6b, 0x3a]), &by_hand);
    assert_eq!(own(&s), kept);
    run(&mut s, "scatter.release", json!({ "fill": fill, "instances": [first, second] }));
    hills_wear(&s, fill, Some([0x2a, 0x6b, 0x3a]), &[third]);
    run(&mut s, "scatter.update", json!({ "fill": fill, "mix": mix_in(&role, None) }));
    hills_wear(&s, fill, None, &[third]);
    assert_eq!(worn(&s, fill)[&third].1.iter().map(|c| c.1).collect::<Vec<_>>(), kept[2]);
    let last = hashes.pop().unwrap();
    for was in hashes.iter().rev() {
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), *was);
    }
    for _ in &hashes {
        call(&r(), &mut s, "history.redo", json!({})).unwrap();
    }
    assert_eq!(hash(&s), last);
}

/// A fill that arranges itself again gives new symbols its mix's colours, in a window and whole alike, and keeps those coloured
/// by hand; a symbol locked or pinned as it is stays so, and a locked one refuses a change of the mix's colours.
#[test]
fn a_fill_that_adapts_gives_its_mixs_colours_and_keeps_those_by_hand() {
    let (mut s, _, _) = island();
    let (fill, role) = coloured_fill(&mut s, json!([rect(-60.0, -60.0, 400.0, 260.0)]), Some("#8a3b2a"));
    let red = Some([0x8a, 0x3b, 0x2a]);
    let hill = *worn(&s, fill).iter().find(|(_, w)| w.0 == HILL).unwrap().0;
    call(&r(), &mut s, "object.restyle", json!({ "ids": [hill], "role": role, "colour": "#102030" })).unwrap();
    let before = worn(&s, fill);
    fill_land(&mut s, rect(200.0, 0.0, 350.0, 200.0));
    let adapted = worn(&s, fill);
    assert!(adapted.keys().any(|id| !before.contains_key(id)), "the new land is filled");
    assert_eq!(adapted.get(&hill), before.get(&hill));
    hills_wear(&s, fill, red, &[hill]);
    call(&r(), &mut s, "scatter.rederive", json!({ "fill": fill })).unwrap();
    assert_eq!(worn(&s, fill), adapted, "derived whole, it is what the window made of it");

    let other = *adapted.iter().find(|(id, w)| w.0 == HILL && **id != hill).unwrap().0;
    call(&r(), &mut s, "object.set_locked", json!({ "ids": [other], "locked": true })).unwrap();
    let held = hash(&s);
    let refused = call(&r(), &mut s, "scatter.update", json!({ "fill": fill, "mix": mix_in(&role, Some("#2a6b3a")) })).unwrap_err();
    assert!(refused.message().english().contains("locked") && hash(&s) == held);
    // One coloured by hand is not changed by it, so its lock refuses nothing.
    call(&r(), &mut s, "object.set_locked", json!({ "ids": [other], "locked": false })).unwrap();
    call(&r(), &mut s, "object.set_locked", json!({ "ids": [hill], "locked": true })).unwrap();
    call(&r(), &mut s, "scatter.update", json!({ "fill": fill, "mix": mix_in(&role, Some("#2a6b3a")) })).unwrap();
    hills_wear(&s, fill, Some([0x2a, 0x6b, 0x3a]), &[hill]);
    assert_eq!(worn(&s, fill)[&hill], before[&hill]);
}

/// The mix's colours are the symbols' own: a copy takes them along as its own, and a colour of the palette that is changed for
/// all it paints changes the mix's too, so the fill keeps it when it is derived again.
#[test]
fn a_mixs_colours_go_with_a_copy_and_follow_the_palette() {
    let (mut s, _, _) = island();
    let (fill, role) = coloured_fill(&mut s, json!([rect(0.0, 0.0, 200.0, 200.0)]), Some("#8a3b2a"));
    let hill = *worn(&s, fill).iter().find(|(_, w)| w.0 == HILL).unwrap().0;
    call(&r(), &mut s, "object.restyle", json!({ "ids": [hill], "role": role, "colour": "#8a3b2a" })).unwrap();
    assert!(worn(&s, fill)[&hill].2);
    let copy = call(&r(), &mut s, "object.duplicate", json!({ "ids": [hill], "offset": [300, 0] })).unwrap().value;
    let map = s.map().unwrap();
    let copies: Vec<_> = map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { area: None, .. })).collect();
    let [copied] = copies[..] else { panic!("{copy}") };
    assert!(matches!(copied.payload(), Payload::Instance { placement, .. } if *placement == PlacementOverrides::default()));
    assert_eq!(copied.content().style, map.object(ObjectId::from_raw(hill).unwrap()).unwrap().content().style);

    call(&r(), &mut s, "look.keep_colour", json!({ "name": "Rust", "colour": "#8a3b2a" })).unwrap();
    call(&r(), &mut s, "look.keep_colour", json!({ "name": "Rust", "colour": "#123456", "was": "Rust", "follow": true })).unwrap();
    let new = Some([0x12, 0x34, 0x56]);
    hills_wear(&s, fill, new, &[hill]);
    let followed = hash(&s);
    call(&r(), &mut s, "scatter.rederive", json!({ "fill": fill })).unwrap();
    assert_eq!(hash(&s), followed, "derived again it is the same");
}

/// Sprayed symbols are placed in their mix's colours, and in the one colour given for all where the mix gives none.
#[test]
fn sprayed_symbols_wear_their_mixs_colours() {
    let (mut s, _, _) = island();
    let (_, role) = coloured_fill(&mut s, json!([rect(0.0, 0.0, 200.0, 200.0)]), None);
    let mut spray = stroke([10.0, 30.0], [190.0, 150.0], 1);
    spray["mix"] = mix_in(&role, Some("#8a3b2a"));
    let ids = |v: &Value| v["instances"].as_array().unwrap().iter().map(|i| ObjectId::from_raw(i.as_u64().unwrap()).unwrap()).collect::<Vec<_>>();
    let made = call(&r(), &mut s, "scatter.spray", spray).unwrap().value;
    let mut hills = 0;
    for id in ids(&made) {
        let o = s.map().unwrap().object(id).unwrap();
        let hill = matches!(o.payload(), Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, area: None, .. } if slot.as_str() == HILL);
        hills += u32::from(hill);
        let own: Vec<_> = o.content().style.colours.iter().map(|c| c.rgba).collect();
        assert_eq!(own, if hill { vec![[0x8a, 0x3b, 0x2a, 255]] } else { vec![] });
    }
    assert!(hills > 0);
    // With a colour for all: the symbol's main one and its shaded side, unless its place in the mix names the main one.
    let hill = ids(&made).into_iter().find(|id| !s.map().unwrap().object(*id).unwrap().content().style.is_empty()).unwrap();
    let main = fantasymapcraft_derive::main_role(&crate::symbol::roles(&s, hill.raw())).unwrap().as_str().to_owned();
    let mut spray = stroke([10.0, 150.0], [190.0, 30.0], 2);
    (spray["mix"], spray["colour"]) = (mix_in(&main, Some("#8a3b2a")), json!("#123456"));
    let made = call(&r(), &mut s, "scatter.spray", spray).unwrap().value;
    let seen: std::collections::BTreeSet<(bool, [u8; 4])> = ids(&made)
        .into_iter()
        .flat_map(|id| {
            let o = s.map().unwrap().object(id).unwrap();
            let hill = matches!(o.payload(), Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, .. } if slot.as_str() == HILL);
            o.content().style.colours.iter().map(|c| (hill, c.rgba)).collect::<Vec<_>>()
        })
        .collect();
    let (hills, others): (Vec<_>, Vec<_>) = seen.into_iter().partition(|(hill, _)| *hill);
    assert_eq!(hills, [(true, [0x8a, 0x3b, 0x2a, 255])], "nothing of the colour for all on what the mix colours");
    assert!(others.contains(&(false, [0x12, 0x34, 0x56, 255])), "{others:?}");
}

/// Colours a mix cannot have are refused before anything is made: no colour role, no colour, a role the symbol does not paint.
#[test]
fn colours_a_mix_cannot_have_are_refused() {
    let (mut s, _, _) = island();
    let look = fantasymapcraft_tools::packs::dev_world_pack().unwrap();
    let hills = look.symbols().filter(|p| p.slot().as_str() == HILL).flat_map(|p| p.parts()).map(|p| p.role).collect::<Vec<_>>();
    let unpainted = fantasymapcraft_pack::Mode::World.roles().iter().find(|role| !hills.contains(role)).unwrap().as_str();
    let before = hash(&s);
    for (colours, says) in
        [(json!({ "leafage": "#112233" }), "colour roles"), (json!({ "ink": "red" }), "#rrggbb"), (json!({ unpainted: "#112233" }), "its colour roles are")]
    {
        let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 7);
        ask["mix"] = json!([{ "slot": HILL, "colours": colours }]);
        let refused = call(&r(), &mut s, "scatter.fill", ask).unwrap_err().message().english();
        assert!(refused.contains(says), "{colours}: {refused}");
        assert_eq!(hash(&s), before);
    }
}

/// A symbol put back to the look's colours is by hand from then on, also one that has none of its own yet: its part of the mix
/// gaining colours later leaves it.
#[test]
fn a_symbol_reset_before_its_mix_has_colours_keeps_the_looks() {
    let (mut s, _, _) = island();
    let (fill, role) = coloured_fill(&mut s, json!([rect(0.0, 0.0, 200.0, 200.0)]), Some("#8a3b2a"));
    let mountains: Vec<u64> = worn(&s, fill).into_iter().filter(|(_, w)| w.0 != HILL).map(|(id, _)| id).collect();
    let [all, one, untouched, ..] = mountains[..] else { panic!("{mountains:?}") };
    call(&r(), &mut s, "object.restyle", json!({ "ids": [all], "reset": true })).unwrap();
    call(&r(), &mut s, "object.restyle", json!({ "ids": [one], "role": role, "reset": true })).unwrap();
    let out = call(&r(), &mut s, "scatter.update", json!({ "fill": fill, "colours": [{ role.as_str(): "#2a6b3a" }, {}] })).unwrap();
    assert!(out.notices.iter().any(|n| n.english().contains("2 symbols coloured by hand")), "{:?}", out.notices);
    let worn = worn(&s, fill);
    for kept in [all, one] {
        assert_eq!((&worn[&kept].1, worn[&kept].2), (&vec![], true));
    }
    assert_eq!(worn[&untouched].1, [(role, [0x2a, 0x6b, 0x3a, 255])]);
}

/// The fill's own mix is made anew from its symbols by place: one named twice stands in it in two colours, in about the shares
/// its numbers say, and no symbol but those drawn before is drawn. What does not fit the mix is refused.
#[test]
fn a_symbol_stands_twice_in_a_mix_in_two_colours() {
    let (mut s, _, _) = island();
    let mut ask = forest(json!([rect(0.0, 0.0, 200.0, 200.0)]), 7);
    (ask["mix"], ask["spacing"]) = (json!([{ "slot": HILL }]), json!(4));
    let fill = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let role = crate::symbol::roles(&s, *instances(&s, fill).keys().next().unwrap())[0].role.as_str().to_owned();
    let drawn = |s: &Session| {
        let of = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Instance { choice, xform, .. } => Some((xform.x, xform.y, format!("{choice:?}"))),
            _ => None,
        };
        s.map().unwrap().objects().iter().filter_map(|o| of(o)).collect::<std::collections::BTreeSet<_>>()
    };
    let (was, before) = (drawn(&s), hash(&s));
    let pale = json!({ "fill": fill, "symbols": [0, 0], "weights": [7, 1], "colours": [{}, { role.as_str(): "#d8cfa0" }] });
    call(&r(), &mut s, "scatter.update", pale).unwrap();
    assert_eq!(drawn(&s), was, "the same drawings in the same places");
    let worn = worn(&s, fill);
    let pale = worn.values().filter(|w| !w.1.is_empty()).count();
    assert!(pale > 0 && pale * 4 < worn.len(), "about one in eight: {pale} of {}", worn.len());
    let two = hash(&s);
    for wrong in [
        json!({ "fill": fill, "symbols": [0, 2] }),
        json!({ "fill": fill, "symbols": [] }),
        json!({ "fill": fill, "symbols": [0], "weights": [1, 1] }),
        json!({ "fill": fill, "colours": [{}] }),
        json!({ "fill": fill, "colours": [{}, {}], "mix": [{ "slot": HILL }] }),
    ] {
        assert!(call(&r(), &mut s, "scatter.update", wrong.clone()).is_err(), "{wrong}");
        assert_eq!(hash(&s), two);
    }
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

/// Pasted into another map, a symbol of a coloured mix and one coloured by hand keep the colours they had, placed by hand there.
#[test]
fn a_paste_in_another_map_keeps_the_mixs_colours_and_those_by_hand() {
    let (mut from, _, _) = island();
    let (fill, role) = coloured_fill(&mut from, json!([rect(0.0, 0.0, 200.0, 200.0)]), Some("#8a3b2a"));
    let hills: Vec<u64> = worn(&from, fill).into_iter().filter(|(_, w)| w.0 == HILL).map(|(id, _)| id).collect();
    let (mixed, by_hand) = (hills[0], hills[1]);
    call(&r(), &mut from, "object.restyle", json!({ "ids": [by_hand], "role": role, "colour": "#102030" })).unwrap();
    let taken = call(&r(), &mut from, "object.copy", json!({ "ids": [mixed, by_hand] })).unwrap().value;
    let mut to = symbol_session();
    let out = call(&r(), &mut to, "object.paste", json!({ "arrangement": taken["arrangement"], "at": [0, 0] })).unwrap().value;
    let style = |s: &Session, raw: &Value| {
        let o = s.map().unwrap().object(ObjectId::from_raw(raw.as_u64().unwrap()).unwrap()).unwrap().content().clone();
        assert!(matches!(o.payload, Payload::Instance { area: None, placement, .. } if placement == PlacementOverrides::default()), "{o:?}");
        o.style.colours.iter().map(|c| c.rgba).collect::<Vec<_>>()
    };
    let copied = taken["copied"].as_array().unwrap();
    for (raw, rgba) in [(mixed, [0x8a, 0x3b, 0x2a, 255]), (by_hand, [0x10, 0x20, 0x30, 255])] {
        let at = copied.iter().position(|c| *c == json!(raw)).unwrap();
        assert_eq!(style(&to, &out["pasted"][at]), [rgba]);
    }
}

/// Mountains filled or sprayed with no spacing given stand in a range, in every World look and whether steep or low and broad:
/// closer than half their width, the nearer drawn over the farther. Trees close their crowns (D362), and a spacing given is kept.
#[test]
fn mountains_overlap_in_a_range_unless_a_spacing_is_given() {
    let (r, packs) = (r(), fantasymapcraft_tools::packs::host_packs().unwrap());
    let mut kinds = 0;
    for (pack, look) in [("world-parchment", "parchment"), ("world-pencil", "graphite"), ("world-marker", "black")] {
        for (slot, ranges) in [("terrain.mountain", true), ("terrain.mountain.low", true), ("tree.conifer", false)] {
            let one = packs.iter().find(|p| p.manifest().id.as_str() == pack).unwrap();
            // Its widest ground, in map units at a symbol's own size.
            let widths = one.symbols().filter(|s| s.slot().as_str() == slot).map(|s| {
                let x = || s.footprint().rings().flat_map(|r| r.points()).map(|p| p.x);
                (x().max().unwrap() - x().min().unwrap()) as f64 / s.size().x as f64 * s.info().default_size as f64 / 1024.0
            });
            let Some(width) = widths.reduce(f64::max) else { continue };
            kinds += 1;
            let mut s = Session::new().with_packs(packs.clone());
            call(&r, &mut s, "map.new", json!({ "kind": "world", "title": "Range", "seed": 3 })).unwrap();
            call(&r, &mut s, "look.apply", json!({ "pack": pack, "look": look })).unwrap();
            call(&r, &mut s, "map.set_content_scale", json!({ "scale": 1 })).unwrap();
            let gaps = |s: &Session, ids: &[ObjectId]| -> f64 {
                let at: Vec<[f64; 2]> = ids
                    .iter()
                    .filter_map(|id| match s.map().unwrap().object(*id)?.payload() {
                        Payload::Instance { xform, .. } => Some(mu(xform)),
                        _ => None,
                    })
                    .collect();
                assert!(at.len() > 20, "{pack} {slot}: {}", at.len());
                let near = |a: &[f64; 2]| {
                    at.iter().filter(|b| *b != a).map(|b| ((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])).sqrt()).fold(f64::INFINITY, f64::min)
                };
                at.iter().map(near).sum::<f64>() / at.len() as f64
            };
            let ask = json!({ "polygon": [rect(-20.0, -20.0, 20.0, 20.0)], "mix": [{ "slot": slot }], "keep_on_land": false, "seed": 4 });
            let mut filled = |more: Value| {
                let mut ask = ask.clone();
                ask.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
                let fill = call(&r, &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
                let ids: Vec<ObjectId> = instances(&s, fill).keys().map(|i| ObjectId::from_raw(*i).unwrap()).collect();
                gaps(&s, &ids)
            };
            let (own, apart) = (filled(json!({})), filled(json!({ "spacing": width })));
            // Thinned, a range spreads out evenly. D362 also closes World tree crowns, so
            // thinning them now widens their spacing too; explicit spacing below is still kept.
            let thin = filled(json!({ "density": 0.4 }));
            assert!(thin > 1.3 * own, "{pack} {slot}: {thin} apart at a lower density, {own} at the full one");
            let samples: Vec<Value> = (0..60).map(|i| json!({ "t_ms": i * 10, "x": -60.0 + 2.0 * f64::from(i), "y": 40.0, "scale": 1 })).collect();
            let sprayed =
                call(&r, &mut s, "scatter.spray", json!({ "device": "mouse", "samples": samples, "mix": [{ "slot": slot }], "half_width": 8, "seed": 5 }))
                    .unwrap();
            let ids: Vec<ObjectId> = sprayed.value["instances"].as_array().unwrap().iter().map(|i| ObjectId::from_raw(i.as_u64().unwrap()).unwrap()).collect();
            let drag = gaps(&s, &ids);
            let fill = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap().id();
            let dense = |s: &Session| fantasymapcraft_tools::scatter::density_of(s.map().unwrap(), s.packs(), fill).unwrap();
            assert!((dense(&s) - 1.0).abs() < 1e-3, "{pack} {slot}: as it is filled: {}", dense(&s));
            for share in [0.4, 0.05, 1.0] {
                let (spacing, density) = fantasymapcraft_tools::scatter::spread_of(s.map().unwrap(), s.packs(), fill, share).unwrap();
                call(&r, &mut s, "scatter.update", json!({ "fill": fill.raw(), "spacing": spacing, "density": density })).unwrap();
                assert!((dense(&s) - share).abs() < 1e-3, "{pack} {slot}: {share} is what it says it is: {}", dense(&s));
            }
            assert!(apart >= width, "{pack} {slot}: the spacing given is kept: {apart} of {width}");
            for (how, gap) in [("fill", own), ("drag", drag)] {
                assert_eq!(gap < 0.6 * width, ranges, "{pack} {slot}, {how}: {gap} apart, {width} wide");
            }
        }
    }
    assert!(kinds > 6, "each look has some: {kinds}");
}

/// All of a fill that can be changed is told, as the command that changes it takes it: sent back as it is, it changes nothing; and a
/// fill of any size is told in a bounded answer.
#[test]
fn a_fill_is_told_as_the_command_that_changes_it_takes_it() {
    let r = r();
    let (mut s, land, lake) = island();
    let made = json!({
        "polygon": [rect(10.0, 10.0, 190.0, 190.0)],
        "mix": [{"slot":"terrain.mountain","weight":3,"colours":{"ink":"#8a3b2a"}}, {"slot":"terrain.hill"}],
        "spacing": 8.0, "density": 0.75, "size": [0.5, 1.25], "rotation": [-20, 45], "flip": true, "edge_falloff": 0.25,
        "keep_on_land": true, "avoid": [{"object":lake}], "bound": [{"object":land}], "roads": "feet", "water": "feet", "places": true, "seed": 41,
    });
    let id = call(&r, &mut s, "scatter.fill", made.clone()).unwrap().value["ids"]["object"].as_u64().unwrap();
    let told = |s: &mut Session| call(&r, s, "object.describe", json!({"id":id})).unwrap().value;
    let settings = told(&mut s)["settings"].clone();
    tells_all("scatter.update", &settings, &["lasso", "object", "weights", "colours", "symbols", "stamp"]);
    for k in ["density", "spacing", "seed", "avoid", "bound", "size", "flip"] {
        assert_eq!(settings[k], made[k], "{k}: {settings}");
    }
    assert!(
        settings["mix"][0]["weight"] == 3 && settings["mix"][0]["colours"]["ink"] == "#8a3b2a" && settings["mix"][1]["slot"] == "terrain.hill",
        "{settings}"
    );
    let (stood, before) = (instances(&s, id), hash(&s));
    assert!(!stood.is_empty());
    call(&r, &mut s, "scatter.update", settings.clone()).unwrap();
    assert_eq!((instances(&s, id), hash(&s)), (stood, before), "sent back as it was told");
    // One made on an object says which; a turn all the way round comes back as one.
    call(&r, &mut s, "scatter.update", json!({"fill":id,"object":land,"rotation":[0, 360]})).unwrap();
    let settings = told(&mut s)["settings"].clone();
    assert!(settings["object"] == land && settings.get("polygon").is_none(), "{settings}");
    let before = hash(&s);
    call(&r, &mut s, "scatter.update", settings).unwrap();
    assert_eq!(hash(&s), before);
    // What it kept off is gone, and what it was made on: still an answer the command takes.
    call(&r, &mut s, "object.delete", json!({"ids":[lake, land]})).unwrap();
    let settings = told(&mut s)["settings"].clone();
    assert!(settings["avoid"] == json!([]) && settings["bound"] == json!([]) && settings["polygon"].is_array(), "{settings}");
    call(&r, &mut s, "scatter.update", settings).unwrap();
    // An outline of more points than are told is counted.
    let teeth = (0..1500).map(|i| [10.0 + f64::from(i) * 0.12, if i % 2 == 0 { 10.0 } else { 15.0 }]);
    let ring: Vec<[f64; 2]> = teeth.chain([[190.0, 190.0], [10.0, 190.0]]).collect();
    call(&r, &mut s, "scatter.update", json!({"fill":id,"polygon":[ring]})).unwrap();
    let all = told(&mut s);
    assert!(all["left_out"]["polygon"].as_u64().unwrap() > 1000 && all["settings"].get("polygon").is_none() && all.to_string().len() < 8 << 10, "{all}");
}
