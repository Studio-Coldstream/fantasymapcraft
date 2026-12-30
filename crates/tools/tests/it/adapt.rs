//! Adaptive fills (R5 AD1a, D109, D110, D117): fills that re-arrange as the edits that change what
//! they keep to or off commit, in the same undo step, always what deriving the whole fill again
//! gives.
use super::*;
use std::collections::BTreeMap;

use fantasymapcraft_base::{ObjectId, Sample, Tool};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, FillArea, LayerTarget, Map, PaintedKind, Payload, SourceRef, SourceRole};
use fantasymapcraft_engine::{StrokeSession, StrokeStart, StrokeTarget};

use crate::scatter::{instances, island, rect};

/// An edit a test makes, by name.
type Edit = Box<dyn Fn(&mut Session)>;

fn r() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

fn id(raw: u64) -> ObjectId {
    ObjectId::from_raw(raw).unwrap()
}

/// A forest over `rings` with the defaults by role (kept on land, off roads, rivers and water).
fn woods(rings: Value, seed: u64) -> Value {
    json!({ "polygon": rings, "mix": [{"slot":"terrain.mountain","weight":2},{"slot":"terrain.hill"}], "spacing": 8, "seed": seed })
}

fn new_fill(s: &mut Session, params: Value) -> u64 {
    call(&r(), s, "scatter.fill", params).unwrap().value["fill"].as_u64().unwrap()
}

fn area(s: &Session, fill: u64) -> FillArea {
    match s.map().unwrap().object(id(fill)).unwrap().payload() {
        Payload::FillArea(a) => a.clone(),
        other => panic!("not a fill area: {other:?}"),
    }
}

/// Fill `fill` is what deriving the whole fill again gives on the map as it is, with the same
/// pins and tombstones: a fresh re-derivation on a copy would change nothing.
pub(super) fn settled(s: &Session, fill: u64) {
    let mut copy = s.clone();
    let out = call(&r(), &mut copy, "scatter.preview", json!({"rederive":{"fill":fill}})).unwrap().value;
    assert!(out["updated"] == json!(0) && out["created"] == json!(0) && out["removed"] == json!([]), "fill {fill} is not what deriving it whole gives: {out}");
}

/// The map-unit points of fill `fill`'s live instances (tombstones left out).
pub(super) fn points(s: &Session, fill: u64) -> Vec<[f64; 2]> {
    instances(s, fill)
        .values()
        .filter(|(_, _, p)| !p.tombstone)
        .map(|(_, x, _)| {
            let (a, b) = x.point().to_mu();
            [a.0, b.0]
        })
        .collect()
}

/// How many of fill `fill`'s live instances stand within `d` map units of the line y = `y`
/// between x = 20 and x = 180.
fn near_row(s: &Session, fill: u64, y: f64, d: f64) -> usize {
    points(s, fill).iter().filter(|p| (p[1] - y).abs() < d && (20.0..=180.0).contains(&p[0])).count()
}

/// A road across the island at `y`.
fn road(y: f64) -> Value {
    json!({"class":"road","steps":[[10, y],[190, y]]})
}

/// AD1a's central claim (whole fill): after every kind of edit that moves what a fill reads (a
/// road drawn, moved and joined at a junction, a river drawn, reseeded, given another preset and
/// its end moved, land painted, a layer moved), the fill is what deriving it whole again gives,
/// with the pins, hand moves and tombstones made between the edits.
#[test]
fn adapting_equals_a_fresh_rederivation_with_the_same_pins() {
    let (mut s, _, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 260.0, 200.0)]), 3));
    settled(&s, fill);
    // Between the edits, a tree moved, mirrored (pinned) or deleted by hand, one of those standing.
    let hand = |s: &mut Session, k: usize| {
        let free: Vec<u64> = instances(s, fill).into_iter().filter(|(_, (_, _, p))| *p == Default::default()).map(|(i, _)| i).collect();
        let one = free[(17 * (k + 1)) % free.len()];
        match k % 3 {
            0 => call(&r(), s, "object.transform", json!({"ids":[one],"move_by":[2.5,-1.5]})).unwrap(),
            1 => call(&r(), s, "object.transform", json!({"ids":[one],"flip":"toggle"})).unwrap(),
            _ => call(&r(), s, "object.delete", json!({"ids":[one]})).unwrap(),
        };
    };
    let new = |s: &mut Session, name: &str, params: Value| call(&r(), s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let edits: Vec<(&str, Edit)> = vec![
        (
            "a road",
            Box::new(move |s| {
                new(s, "route.draw", road(150.0));
            }),
        ),
        (
            "a river",
            Box::new(move |s| {
                new(s, "river.draw", json!({"steps":[[30,10],[40,90],[30,190]],"seed":4}));
            }),
        ),
        ("land", Box::new(|s| drop(call(&r(), s, "land.fill_polygon", json!({"rings":[rect(200.0, 0.0, 260.0, 200.0)]})).unwrap()))),
        // What a layer holds does not change: nothing is due.
        ("a layer added", Box::new(|s| drop(call(&r(), s, "layer.add", json!({"core":"world.places","name":"Tracks"})).unwrap()))),
    ];
    for (k, (what, edit)) in edits.iter().enumerate() {
        hand(&mut s, k);
        let before = instances(&s, fill);
        edit(&mut s);
        let moved = instances(&s, fill) != before;
        assert_eq!(moved, *what != "a layer added", "{what} re-arranged the forest, or left it");
        settled(&s, fill);
    }
    // Edits of what is there: the road moved and joined by another at a junction; the river
    // reseeded, given another preset, its end moved.
    let lines = |s: &Session, core: CoreKind| -> Vec<u64> {
        let map = s.map().unwrap();
        map.layer(core)
            .unwrap()
            .nodes
            .iter()
            .flat_map(|n| n.objects().iter())
            .filter(|&&o| matches!(map.object(o).unwrap().payload(), Payload::Line(_)))
            .map(|o| o.raw())
            .collect()
    };
    let (places, rivers) = (lines(&s, CoreKind::WorldPlaces), lines(&s, CoreKind::WorldWater));
    let (road_id, river) = (places[0], rivers[0]);
    let more: Vec<(&str, Value)> = vec![
        ("route.edit", json!({"id":road_id,"steps":[{"move":{"index":1,"x":190,"y":120}}]})),
        ("route.draw", json!({"class":"road","steps":[[100,20],[100,133]],"ends":{"last":{"route":{"id":road_id,"reach":4}}}})),
        ("river.reseed", json!({"ids":[river],"seed":11})),
        ("river.edit", json!({"id":river,"preset":{"amplitude":6,"wavelength":30}})),
        ("river.edit", json!({"id":river,"steps":[{"move":{"index":2,"x":60,"y":190}}]})),
    ];
    for (k, (name, params)) in more.into_iter().enumerate() {
        hand(&mut s, k);
        let before = instances(&s, fill);
        call(&r(), &mut s, name, params.clone()).unwrap_or_else(|e| panic!("{name} {params}: {e:?}"));
        assert_ne!(instances(&s, fill), before, "{name} re-arranged the forest");
        settled(&s, fill);
    }
}

/// D110 (4): a road and the trees it moved are one transaction and one undo step: undo takes
/// both back, redo gives both again.
#[test]
fn a_road_and_the_trees_it_moved_are_one_undo_step() {
    let (mut s, _, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 5));
    assert!(near_row(&s, fill, 150.0, 1.0) > 0, "trees stand where the road goes");
    let (before, trees) = (hash(&s), instances(&s, fill));
    let out = call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    assert_eq!(out.value["adapted"][0]["fill"], json!(fill), "{}", out.value);
    assert!(out.notices.iter().all(|m| !m.english().contains("Fill")), "nothing is said of an ordinary re-arranging: {:?}", out.notices);
    assert_eq!(near_row(&s, fill, 150.0, 1.0), 0, "the road is clear of trees");
    settled(&s, fill);
    let after = hash(&s);
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    assert_eq!(instances(&s, fill), trees);
    call(&r(), &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), after);
}

/// A pen-up path around (`x`, `y`): an octagon 12 map units out, sampled 5 times along each side.
pub(super) fn circle(x: f64, y: f64) -> Vec<Sample> {
    const AT: [(f64, f64); 9] = [(12.0, 0.0), (8.5, 8.5), (0.0, 12.0), (-8.5, 8.5), (-12.0, 0.0), (-8.5, -8.5), (0.0, -12.0), (8.5, -8.5), (12.0, 0.0)];
    let mut out = Vec::new();
    for w in AT.windows(2) {
        let [(ax, ay), (bx, by)] = [w[0], w[1]];
        for k in 0..5 {
            let t = f64::from(k) / 5.0;
            let i = out.len() as f64;
            out.push(Sample {
                t_ms: 8.0 * i,
                x: x + ax + (bx - ax) * t,
                y: y + ay + (by - ay) * t,
                scale: 0.5,
                pressure: None,
                tilt: None,
                twist: None,
                tool: Tool::Mouse,
            });
        }
    }
    out
}

/// D110 (4), P2-9: a pond painted into a forest with a brush re-arranges it at pen-up, in the
/// stroke's transaction, as a command would.
#[test]
fn a_pond_painted_into_a_forest_rearranges_it_at_pen_up() {
    let (mut s, _, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 9));
    let inside = |s: &Session| points(s, fill).iter().filter(|p| (p[0] - 150.0) * (p[0] - 150.0) + (p[1] - 150.0) * (p[1] - 150.0) < 11.0 * 11.0).count();
    assert!(inside(&s) > 0);
    let start = StrokeStart {
        target: StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldWater, layer: None },
        brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
        mode: Mode::Add,
        device: Device::Mouse,
        seed: None,
        roughness: None,
    };
    let ui = Authority::without_files(Caller::Ui);
    let mut stroke = StrokeSession::begin(&mut s, start, &ui).unwrap();
    for chunk in circle(150.0, 150.0).chunks(5) {
        stroke.push(&mut s, chunk).unwrap();
    }
    let before = instances(&s, fill);
    stroke.seal(&mut s).unwrap();
    let settled_all = s.settle();
    assert!(
        settled_all.iter().all(|x| matches!(x, fantasymapcraft_engine::Settled::Committed(c) if c.outcome.value["adapted"][0]["fill"] == json!(fill))),
        "{settled_all:?}"
    );
    assert_ne!(instances(&s, fill), before);
    assert_eq!(inside(&s), 0, "no tree stands in the pond");
    settled(&s, fill);
}

/// D110 (3): a fill switched off does not move; switched on, it is derived again once, keeping
/// its pins, in one undo step.
#[test]
fn a_frozen_fill_does_not_move_and_switching_it_on_rederives_once_keeping_pins() {
    let (mut s, _, _) = island();
    let mut ask = woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 4);
    ask["adapts"] = json!(false);
    let fill = new_fill(&mut s, ask);
    let pinned = *instances(&s, fill).keys().nth(3).unwrap();
    call(&r(), &mut s, "object.transform", json!({"ids":[pinned],"flip":"toggle"})).unwrap();
    let frozen = instances(&s, fill);
    let out = call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    assert!(out.value.get("adapted").is_none(), "{}", out.value);
    assert_eq!(instances(&s, fill), frozen, "a frozen fill does not move");
    let before = hash(&s);
    let out = call(&r(), &mut s, "scatter.adapt", json!({"fills":[fill],"on":true})).unwrap().value;
    assert_eq!(out["switched"], json!([fill]));
    assert!(area(&s, fill).adapts);
    assert_eq!(near_row(&s, fill, 150.0, 1.0), 0, "switched on, it makes room for the road");
    assert_eq!(instances(&s, fill)[&pinned], frozen[&pinned], "the pin is kept");
    settled(&s, fill);
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo step");
    // Switched off by its layer (the layer row's switch), it says so; the query says off.
    let layer = s.map().unwrap().layer(CoreKind::WorldTerrain).unwrap().insert_into.0.raw();
    call(&r(), &mut s, "scatter.adapt", json!({"layer":layer,"on":true})).unwrap();
    assert_eq!(call(&r(), &mut s, "scatter.adapting", json!({"layer":layer})).unwrap().value["state"], json!("on"));
    let other = new_fill(&mut s, json!({"polygon":[rect(0.0, 0.0, 50.0, 50.0)],"mix":[{"slot":"terrain.hill"}],"spacing":8,"adapts":false}));
    assert_eq!(call(&r(), &mut s, "scatter.adapting", json!({"layer":layer})).unwrap().value["state"], json!("mixed"));
    call(&r(), &mut s, "scatter.adapt", json!({"layer":layer,"on":false})).unwrap();
    let state = call(&r(), &mut s, "scatter.adapting", json!({"layer":layer})).unwrap().value;
    assert!(state["state"] == json!("off") && state["off"].as_array().unwrap().contains(&json!(other)), "{state}");
}

/// D110 (1): a tree moved, swapped or deleted by hand stays as it is through re-arranging, until
/// it is let adapt again; then it takes its place from the fill once more.
#[test]
fn a_hand_moved_swapped_or_deleted_tree_stays_until_released() {
    let (mut s, _, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 6));
    let trees = instances(&s, fill);
    // Three trees close to where the road will go.
    let mut by_row: Vec<(u64, f64)> = trees.iter().map(|(&i, (_, x, _))| (i, (x.point().to_mu().1.0 - 150.0).abs())).collect();
    by_row.sort_by(|a, b| a.1.total_cmp(&b.1));
    let [moved, swapped, deleted] = [by_row[0].0, by_row[1].0, by_row[2].0];
    call(&r(), &mut s, "object.transform", json!({"ids":[moved],"move_by":[0.5,0]})).unwrap();
    call(&r(), &mut s, "symbol.swap", json!({"ids":[swapped],"item":"mountain-b"})).unwrap();
    call(&r(), &mut s, "object.delete", json!({"ids":[deleted]})).unwrap();
    let kept = instances(&s, fill);
    call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    let after = instances(&s, fill);
    assert_eq!(after[&moved].1, kept[&moved].1, "the hand move stays");
    assert!(after[&swapped].2.variant, "the swap stays");
    assert!(after[&deleted].2.tombstone, "the deletion stays");
    settled(&s, fill);
    let out = call(&r(), &mut s, "scatter.release", json!({"fill":fill,"instances":[moved,swapped,deleted]})).unwrap().value;
    assert_eq!(out["released"], json!([moved, swapped, deleted].iter().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>()));
    let now = instances(&s, fill);
    for i in [moved, swapped, deleted] {
        assert!(now.get(&i).is_none_or(|(_, _, p)| *p == Default::default()), "instance {i} adapts again");
    }
    settled(&s, fill);
}

/// D110 (2): a bound source changes where the whole fill may stand: linking one re-derives the
/// whole fill, far from anything that moved too; unlinking it gives the fill back.
#[test]
fn linking_or_unlinking_a_bound_source_rederives_the_whole_fill() {
    let (mut s, _, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 7));
    let before = instances(&s, fill);
    let realm =
        call(&r(), &mut s, "realm.draw", json!({"name":"West","colour":"realm_1","rings":[[[0,0],[100,0],[100,200],[0,200]]]})).unwrap().value["ids"]["object"]
            .as_u64()
            .unwrap();
    let out = call(&r(), &mut s, "scatter.link", json!({"fill":fill,"role":"bound","of":{"object":realm}})).unwrap().value;
    assert!(out["rederived"].is_object(), "{out}");
    assert!(points(&s, fill).iter().all(|p| p[0] <= 100.0), "the whole fill keeps to the realm, its far east too");
    assert!(area(&s, fill).sources.contains(&fantasymapcraft_doc::FillSource { role: SourceRole::Bound, of: SourceRef::Object(id(realm)) }));
    settled(&s, fill);
    call(&r(), &mut s, "scatter.unlink", json!({"fill":fill,"role":"bound","of":{"object":realm}})).unwrap();
    assert_eq!(instances(&s, fill).len(), before.len(), "unlinked, the fill stands where it stood");
    settled(&s, fill);
    let refused = call(&r(), &mut s, "scatter.unlink", json!({"fill":fill,"role":"bound","of":{"object":realm}})).unwrap_err();
    assert!(refused.error.to_string().contains("no such source") || format!("{:?}", refused.error).contains("no such source"));
}

/// A biome is a source where it is named (R5 BI1a), followed as it is painted, and nothing where
/// only its layer is: the land layer is its land.
#[test]
fn a_fill_follows_a_biome_it_keeps_off_and_a_bound_land_layer_is_its_land_alone() {
    let (mut s, _, _) = island();
    let paint = |s: &mut Session, erase: bool, y: f64| {
        let mut ask = json!({ "radius": 15, "device": "synthetic", "default_scale": 1, "samples": [{"t_ms":0,"x":20,"y":y},{"t_ms":9,"x":240,"y":y}] });
        if erase {
            ask["erase"] = json!(true);
        } else {
            (ask["colour"], ask["softness"]) = (json!("biome_marsh"), json!(0));
        }
        call(&r(), s, "biome.paint", ask).unwrap().value
    };
    let marsh = paint(&mut s, false, 50.0)["object"].as_u64().unwrap();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 260.0, 200.0)]), 7));
    assert!(near_row(&s, fill, 50.0, 10.0) > 0, "a forest grows on a biome unless told not to");
    call(&r(), &mut s, "scatter.link", json!({"fill":fill,"role":"bound","of":{"core":"world.land"}})).unwrap();
    assert!(points(&s, fill).iter().all(|p| p[0] <= 200.0), "kept on the island, not on the marsh past it");
    call(&r(), &mut s, "scatter.link", json!({"fill":fill,"role":"avoid","of":{"object":marsh}})).unwrap();
    assert_eq!(near_row(&s, fill, 50.0, 10.0), 0);
    assert!(near_row(&s, fill, 120.0, 10.0) > 0);
    paint(&mut s, false, 120.0);
    assert_eq!(near_row(&s, fill, 120.0, 10.0), 0, "the marsh grew, and the forest made way");
    settled(&s, fill);
    paint(&mut s, true, 50.0);
    assert!(near_row(&s, fill, 50.0, 10.0) > 0, "and came back where it went");
    settled(&s, fill);
}

/// D110 (2): a new fill on a world map, given no links, keeps to land and off roads, rivers and
/// water, including layers added to them later; an explicit `[]` or `false` means none.
#[test]
fn defaults_follow_roads_rivers_water_and_land_including_layers_added_later() {
    let (mut s, _, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 260.0, 200.0)]), 8));
    let a = area(&s, fill);
    assert!(a.adapts && a.keep_on_land);
    for core in [CoreKind::WorldPlaces, CoreKind::WorldWater] {
        assert!(a.sources.contains(&fantasymapcraft_doc::FillSource { role: SourceRole::Avoid, of: SourceRef::Core(core) }), "{:?}", a.sources);
    }
    assert!(points(&s, fill).iter().all(|p| p[0] <= 200.0), "kept on the island");
    // A layer added to the roads later, and a road in it.
    let layer = call(&r(), &mut s, "layer.add", json!({"core":"world.places","name":"Byways"})).unwrap().value["ids"]["layer"].as_u64();
    let mut ask = road(150.0);
    if let Some(l) = layer {
        ask["layer"] = json!(l);
    }
    call(&r(), &mut s, "route.draw", ask).unwrap();
    assert_eq!(near_row(&s, fill, 150.0, 1.0), 0);
    call(
        &r(),
        &mut s,
        "river.draw",
        json!({"steps":[[150,10],[150,190]],"seed":2,"preset":{"amplitude":4,"wavelength":24,"mouth_width":4,"taper":0.6,"jaggedness":0.3}}),
    )
    .unwrap();
    assert_eq!(points(&s, fill).iter().filter(|p| (p[0] - 150.0).abs() < 1.0 && (20.0..=140.0).contains(&p[1])).count(), 0, "the river is clear");
    // More land: the fill grows onto it.
    call(&r(), &mut s, "land.fill_polygon", json!({"rings":[rect(200.0, 0.0, 260.0, 200.0)]})).unwrap();
    assert!(points(&s, fill).iter().any(|p| p[0] > 205.0), "symbols stand on the new land");
    settled(&s, fill);
    // Explicitly none.
    let bare = new_fill(&mut s, json!({"polygon":[rect(0.0, 0.0, 50.0, 50.0)],"mix":[{"slot":"terrain.hill"}],"spacing":8,"avoid":[]}));
    let b = area(&s, bare);
    assert!(!b.keep_on_land && b.sources.is_empty() && b.adapts);
}

/// Moves object `object` of `s`'s map into user layer `layer` of its core layer, at the top.
fn moved_into(s: &Session, object: u64, layer: fantasymapcraft_doc::LayerId) -> Session {
    let map = s.map().unwrap();
    let content = map.object(id(object)).unwrap().content().clone();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let map = map.without_object(id(object)).unwrap();
    let at = map.layers().iter().find_map(|c| c.node(layer)).unwrap().objects().len();
    let map = map.with_object_restored(layer, at, id(object), content, &mut bk).unwrap();
    reopened(map)
}

fn reopened(map: Map) -> Session {
    let packs = [fantasymapcraft_engine::looks::development_pack().unwrap(), fantasymapcraft_tools::packs::dev_world_pack().unwrap()];
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    Session::with_map(map, None).unwrap().with_look(look).with_packs(packs)
}

/// D54, D117 (2): a road through a locked forest goes ahead and leaves it as it is, saying so;
/// unlocking does not re-arrange it, "re-arrange now" does. An instance in a locked layer, even
/// one other than its fill's, or a locked layer group, is held, kept bit for bit.
#[test]
fn locked_fills_are_left_and_named_and_locked_instances_held_in_any_layer() {
    let (mut s, _, _) = island();
    let terrain = s.map().unwrap().layer(CoreKind::WorldTerrain).unwrap().insert_into.0.raw();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 2));
    call(&r(), &mut s, "layer.set_locked", json!({"layer":terrain,"on":true})).unwrap();
    let locked = instances(&s, fill);
    let out = call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    assert_eq!(out.value["not_adapted"], json!([{"fill":fill,"reason":"locked"}]), "{}", out.value);
    assert!(out.notices.iter().any(|m| m.english().contains("locked") && m.english().contains(&fill.to_string())), "{:?}", out.notices);
    assert_eq!(instances(&s, fill), locked, "the locked forest is left as it was");
    call(&r(), &mut s, "layer.set_locked", json!({"layer":terrain,"on":false})).unwrap();
    assert_eq!(instances(&s, fill), locked, "unlocking re-arranges nothing");
    call(&r(), &mut s, "scatter.rederive", json!({"fill":fill})).unwrap();
    assert_eq!(near_row(&s, fill, 150.0, 1.0), 0, "re-arranging now does");
    // An instance on the next road, moved into a locked layer of its own: held as it is.
    let row = |s: &Session, y: f64| {
        let mut v: Vec<(u64, f64)> = instances(s, fill)
            .iter()
            .filter(|(_, (_, x, p))| !p.tombstone && (40.0..=160.0).contains(&x.point().to_mu().0.0))
            .map(|(&i, (_, x, _))| (i, (x.point().to_mu().1.0 - y).abs()))
            .collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert!(v[0].1 < 2.0, "a tree stands on the next road: {v:?}");
        v[0].0
    };
    let tree = row(&s, 50.0);
    let other = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Old trees"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let mut s = moved_into(&s, tree, fantasymapcraft_doc::LayerId(id(other)));
    let map = s.map().unwrap().with_locked(LayerTarget::Node(fantasymapcraft_doc::LayerId(id(other))), true).unwrap();
    s = reopened(map);
    let held = instances(&s, fill)[&tree];
    let out = call(&r(), &mut s, "route.draw", road(50.0)).unwrap().value;
    assert_eq!(out["adapted"][0]["fill"], json!(fill), "the forest re-arranges around the locked tree: {out}");
    assert!(area(&s, fill).adapts);
    assert_eq!(instances(&s, fill)[&tree], held, "the locked tree is kept bit for bit");
    assert_eq!(near_row(&s, fill, 50.0, 1.0), usize::from((held.1.point().to_mu().1.0 - 50.0).abs() < 1.0), "every other tree made room");
}

/// The members of a cycle of adapting fills, what reads them, and a fill more than four edges
/// from the edit are switched off and named; a command that would close a cycle is refused by
/// name.
#[test]
fn cycle_components_their_downstream_and_deep_fills_are_frozen_and_named() {
    // A chain: each fill takes the area of the one before; the first's area changes.
    let (mut s, _, _) = island();
    let mut chain = vec![new_fill(&mut s, woods(json!([rect(0.0, 0.0, 60.0, 60.0)]), 1))];
    for k in 0..6 {
        let prev = *chain.last().unwrap();
        chain.push(new_fill(&mut s, json!({"object":prev,"mix":[{"slot":"terrain.hill"}],"spacing":8,"seed":k})));
    }
    let out = call(&r(), &mut s, "scatter.update", json!({"fill":chain[0],"polygon":[rect(0.0, 0.0, 70.0, 70.0)]})).unwrap().value;
    let adapted: Vec<u64> = out["adapted"].as_array().unwrap().iter().map(|a| a["fill"].as_u64().unwrap()).collect();
    assert_eq!(adapted, chain[1..6].to_vec(), "four edges deep and no further: {out}");
    assert_eq!(out["not_adapted"], json!([{"fill":chain[6],"reason":"depth"}]));
    assert!(!area(&s, chain[6]).adapts && area(&s, chain[5]).adapts);
    // A cycle that appears through layers: each of two fills keeps off the other's layer, and a
    // third reads the second. The first takes its area from an object (a realm), so an edit of
    // that object would move what the second keeps off while it re-arranges: the cycle can carry
    // a change, and it is refused by the commands and switched off by the step (#224).
    let (s0, _, _) = island();
    let mut s = s0;
    let la = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"A"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let lb = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"B"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let lc = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"C"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let mk = |s: &mut Session, layer: u64, x: f64, avoid: Value| {
        new_fill(
            s,
            json!({"polygon":[rect(x, 0.0, x + 60.0, 200.0)],"mix":[{"slot":"terrain.hill"}],"spacing":8,"core":"world.terrain","layer":layer,"keep_on_land":true,"avoid":avoid}),
        )
    };
    let island_land = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Painted { .. })).unwrap().id().raw();
    let a = new_fill(
        &mut s,
        json!({"object":island_land,"mix":[{"slot":"terrain.hill"}],"spacing":8,"core":"world.terrain","layer":la,"keep_on_land":true,"avoid":[{"core":"world.places"}]}),
    );
    let b = mk(&mut s, lb, 60.0, json!([{"layer":la},{"core":"world.places"}]));
    let c = mk(&mut s, lc, 120.0, json!([{"layer":lb},{"core":"world.places"}]));
    let refused = call(&r(), &mut s, "scatter.link", json!({"fill":a,"role":"avoid","of":{"layer":lb}})).unwrap_err();
    let text = fantasymapcraft_base::Explain::message(&refused).english();
    assert!(text.contains("circle") && text.contains(&format!("fill {a} takes its area from object {island_land}")), "{text}");
    let map = s.map().unwrap();
    let mut content = map.object(id(a)).unwrap().content().clone();
    if let Payload::FillArea(f) = &mut content.payload {
        f.sources.push(fantasymapcraft_doc::FillSource { role: SourceRole::Avoid, of: SourceRef::Layer(fantasymapcraft_doc::LayerId(id(lb))) });
        f.sources.sort();
    }
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let mut s = reopened(map.with_object(id(a), content, &mut bk).unwrap());
    let out = call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    let mut off: Vec<(u64, String)> =
        out.value["not_adapted"].as_array().unwrap().iter().map(|n| (n["fill"].as_u64().unwrap(), n["reason"].as_str().unwrap().to_owned())).collect();
    off.sort();
    assert_eq!(off, vec![(a, "cycle".to_owned()), (b, "cycle".to_owned()), (c, "cycle".to_owned())], "{}", out.value);
    assert!([a, b, c].iter().all(|&f| !area(&s, f).adapts));
    assert!(out.notices.iter().filter(|m| m.english().contains("switched off") && m.english().contains("takes its area")).count() >= 3);
}

/// #224: two forests that each keep off the other's layer, both with areas of their own, form a
/// cycle that cannot carry a change: re-arranging one moves its trees, never its area, which is
/// all the other reads. The link that closes it is allowed, and both keep adapting, each what
/// deriving it whole gives, as does a fill that reads them.
#[test]
fn two_forests_that_keep_off_each_other_keep_adapting() {
    let (mut s, _, _) = island();
    let add =
        |s: &mut Session, name: &str| call(&r(), s, "layer.add", json!({"core":"world.terrain","name":name})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let (la, lb, lc) = (add(&mut s, "A"), add(&mut s, "B"), add(&mut s, "C"));
    let mk = |s: &mut Session, layer: u64, x0: f64, x1: f64, avoid: Value| {
        new_fill(
            s,
            json!({"polygon":[rect(x0, 0.0, x1, 200.0)],"mix":[{"slot":"terrain.hill"}],"spacing":8,"core":"world.terrain","layer":layer,"keep_on_land":true,"avoid":avoid}),
        )
    };
    // Overlapping: each keeps off the other's area.
    let a = mk(&mut s, la, 0.0, 110.0, json!([{"core":"world.places"}]));
    let b = mk(&mut s, lb, 90.0, 200.0, json!([{"layer":la},{"core":"world.places"}]));
    let c = mk(&mut s, lc, 0.0, 200.0, json!([{"layer":lb},{"core":"world.places"}]));
    let linked = call(&r(), &mut s, "scatter.link", json!({"fill":a,"role":"avoid","of":{"layer":lb}})).unwrap().value;
    assert!(linked.get("not_adapted").is_none(), "{linked}");
    let between = |s: &Session, f: u64| points(s, f).iter().filter(|p| (90.0..110.0).contains(&p[0])).count();
    assert_eq!(between(&s, a), 0, "a keeps off b's area");
    assert_eq!(between(&s, b), 0, "b keeps off a's area");
    for (k, y) in [150.0, 60.0].into_iter().enumerate() {
        let (ta, tb) = (instances(&s, a), instances(&s, b));
        let out = call(&r(), &mut s, "route.draw", road(y)).unwrap().value;
        assert!(out.get("not_adapted").is_none(), "road {k}: {out}");
        let adapted: Vec<u64> = out["adapted"].as_array().unwrap().iter().map(|x| x["fill"].as_u64().unwrap()).collect();
        assert!(adapted.contains(&a) && adapted.contains(&b), "road {k}: {out}");
        assert!(instances(&s, a) != ta && instances(&s, b) != tb, "road {k}: both re-arranged");
        assert!([a, b, c].iter().all(|&f| area(&s, f).adapts));
        for f in [a, b, c] {
            settled(&s, f);
        }
    }
}

/// D117 (3): each fill re-arranges, or is left as it stands, marked and named when it does not fit the edit,
/// or, when even that does not fit, the edit is refused by name and nothing changes; what
/// commits can always be undone.
#[test]
fn each_fill_adapts_or_freezes_or_the_edit_is_refused_and_undo_always_fits() {
    let (s0, _, _) = island();
    let mut base = s0;
    let fill = new_fill(&mut base, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 12));
    // The least limit the road fits alone (no fill adapting).
    let alone = |limit: usize| {
        let mut s = base.clone().with_edit_limit(limit).unwrap();
        call(&r(), &mut s, "scatter.adapt", json!({"fills":[fill],"on":false})).ok()?;
        call(&r(), &mut s, "route.draw", road(150.0)).ok()
    };
    let (mut lo, mut hi) = (1usize, fantasymapcraft_engine::EDIT_LIMIT);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if alone(mid).is_some() { hi = mid } else { lo = mid + 1 }
    }
    // There: the forest does not fit beside the road, nor does the mark that it is to be arranged later: refused.
    let mut s = base.clone().with_edit_limit(lo).unwrap();
    let before = hash(&s);
    let refused = call(&r(), &mut s, "route.draw", road(150.0)).unwrap_err();
    assert!(format!("{:?}", refused.error).contains("too large to store together"), "{:?}", refused.error);
    assert_eq!(hash(&s), before, "nothing changed");
    // With room for the mark, but not to re-arrange it: left as it stands, still adapting, and named; asked for on its own it is arranged.
    let mut s = base.clone().with_edit_limit(lo + 4096).unwrap();
    let stood = points(&s, fill);
    let out = call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    assert_eq!(out.value["not_adapted"], json!([{"fill":fill,"reason":"budget"}]), "{}", out.value);
    assert!(out.notices.iter().any(|m| m.english().contains("left as it stands") && m.english().contains("scatter.rederive")));
    assert!(area(&s, fill).adapts && area(&s, fill).settled.is_none() && points(&s, fill) == stood);
    let mut later = Session::with_map(s.map().unwrap().clone(), None).unwrap().with_packs(s.packs().to_vec());
    call(&r(), &mut later, "scatter.rederive", json!({ "fill": fill })).unwrap();
    assert!(near_row(&later, fill, 150.0, 1.0) == 0 && area(&later, fill).settled.is_some());
    let committed = hash(&s);
    call(&r(), &mut s, "history.undo", json!({})).unwrap_or_else(|e| panic!("its undo fits: {e:?}"));
    assert_ne!(hash(&s), committed);
    // With room for both, it re-arranges, and its undo fits too.
    let mut s = base.clone();
    call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), hash(&base));
}

/// A fill admitted before the edit, or grown by an edit still pending beneath it, is re-arranged
/// when the edit commits: what is due is found on the committed map.
#[test]
fn a_fill_appearing_or_growing_beneath_a_pending_edit_is_adapted_at_commit() {
    let (mut s, _, _) = island();
    let reg = r();
    let (authority, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
    let admit = |s: &mut Session, name: &str, params: Value| match reg
        .admit(s, name, params, &fantasymapcraft_engine::Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress })
        .unwrap()
    {
        fantasymapcraft_engine::Admission::Pending { admitted, .. } => admitted,
        fantasymapcraft_engine::Admission::Done(_) => panic!("{name} is an edit"),
    };
    admit(&mut s, "scatter.fill", woods(json!([rect(0.0, 0.0, 120.0, 200.0)]), 14));
    let fill = s.view().0.unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap().id().raw();
    admit(&mut s, "scatter.update", json!({"fill":fill,"polygon":[rect(0.0, 0.0, 200.0, 200.0)]}));
    admit(&mut s, "route.draw", road(150.0));
    let settled_all = s.settle();
    assert!(settled_all.iter().all(|x| matches!(x, fantasymapcraft_engine::Settled::Committed(_))), "{settled_all:?}");
    assert!(points(&s, fill).iter().any(|p| p[0] > 130.0), "the fill grew");
    assert_eq!(near_row(&s, fill, 150.0, 1.0), 0, "and made room for the road, east of where it stood when the road was admitted too");
    settled(&s, fill);
}

/// P2-2: a Keep is `base_changed` when what the fills it would re-arrange read changed since its
/// preview: their links (roles), what their layers hold, a lock, or a fill switched on where none
/// adapted.
#[test]
fn a_keep_after_adapting_fills_their_roles_or_membership_changed_is_base_changed() {
    let (s0, _, _) = island();
    let mut base = s0;
    let fill = new_fill(&mut base, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 15));
    // The fill kept goes into a layer of its own, reading nothing the forest's changes touch: only
    // what the forest reads binds it.
    let own = call(&r(), &mut base, "layer.add", json!({"core":"world.terrain","name":"Kept"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let ask = json!({"polygon":[rect(0.0, 0.0, 30.0, 30.0)],"mix":[{"slot":"terrain.hill"}],"spacing":8,"adapts":false,"avoid":[],"core":"world.terrain","layer":own});
    let keep = |s: &mut Session| {
        let shown = call(&r(), s, "scatter.preview", json!({"fill":ask})).unwrap().value;
        let mut p = ask.clone();
        p["stamp"] = shown["stamp"].clone();
        p
    };
    let terrain = call(&r(), &mut base, "object.describe", json!({"id":fill})).unwrap().value["layer"].as_u64().unwrap();
    assert_ne!(terrain, own);
    let changes: Vec<(&str, Edit)> = vec![
        ("a role", Box::new(move |s| drop(call(&r(), s, "scatter.link", json!({"fill":fill,"role":"bound","of":{"core":"world.realms"}})).unwrap()))),
        ("membership", Box::new(|s| drop(call(&r(), s, "route.draw", json!({"class":"trail","steps":[[300,300],[320,320]]})).unwrap()))),
        ("a lock", Box::new(move |s| drop(call(&r(), s, "layer.set_locked", json!({"layer":terrain,"on":true})).unwrap()))),
        ("switched off", Box::new(move |s| drop(call(&r(), s, "scatter.adapt", json!({"fills":[fill],"on":false})).unwrap()))),
    ];
    let mut missed = Vec::new();
    for (what, change) in &changes {
        let mut s = base.clone();
        let p = keep(&mut s);
        change(&mut s);
        if call(&r(), &mut s, "scatter.fill", p).err().map(|e| e.error) != Some(fantasymapcraft_engine::ToolError::BaseChanged) {
            missed.push(*what);
        }
    }
    assert!(missed.is_empty(), "a Keep after these changes was not base_changed: {missed:?}");
    // From none: no fill adapts at the preview; one is switched on before the Keep.
    let mut s = base.clone();
    call(&r(), &mut s, "scatter.adapt", json!({"fills":[fill],"on":false})).unwrap();
    let p = keep(&mut s);
    call(&r(), &mut s, "scatter.adapt", json!({"fills":[fill],"on":true})).unwrap();
    assert_eq!(call(&r(), &mut s, "scatter.fill", p).unwrap_err().error, fantasymapcraft_engine::ToolError::BaseChanged, "from none");
    // Nothing changed: the Keep commits.
    let mut s = base.clone();
    let p = keep(&mut s);
    call(&r(), &mut s, "scatter.fill", p).unwrap();
}

/// A preview shows what its edit would re-arrange, and its Keep re-arranges exactly that.
#[test]
fn a_preview_and_its_keep_rearrange_the_same_instances() {
    let (mut s, _, _) = island();
    let lb = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Peaks"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let mut ask = woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 16);
    ask["avoid"] = json!([{"layer":lb}]);
    let fill = new_fill(&mut s, ask);
    let peaks = json!({"polygon":[rect(120.0, 120.0, 180.0, 180.0)],"mix":[{"slot":"terrain.mountain"}],"spacing":12,"core":"world.terrain","layer":lb,"keep_on_land":true,"avoid":[]});
    let shown = call(&r(), &mut s, "scatter.preview", json!({"fill":peaks})).unwrap().value;
    assert_eq!(shown["adapted"][0]["fill"], json!(fill), "{shown}");
    let mut p = peaks.clone();
    p["stamp"] = shown["stamp"].clone();
    let kept = call(&r(), &mut s, "scatter.fill", p).unwrap().value;
    assert_eq!(kept["adapted"][0]["digest"], shown["adapted"][0]["digest"], "the Keep re-arranges what the preview showed");
    assert_eq!(kept["adapted"][0]["removed"].as_array().unwrap().len(), shown["adapted"][0]["removed"].as_array().unwrap().len());
    settled(&s, fill);
}

/// `name` with `params` committed on a copy of `before` with no dependents: the map it gives and
/// its patches, for the step to be run on by hand.
fn edited(before: &Map, name: &str, params: Value) -> (Map, Vec<fantasymapcraft_format::Patch>) {
    let r = Registry::with_all_tools().unwrap();
    let mut s = Session::with_map(before.clone(), None).unwrap();
    let (authority, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
    r.admit(&mut s, name, params, &fantasymapcraft_engine::Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress }).unwrap();
    let Some(fantasymapcraft_engine::Settled::Committed(c)) = s.commit_next() else { panic!("{name} commits") };
    (s.map().unwrap().clone(), c.patches)
}

/// The fills' step run on `before` and `after` (with `primary`'s patches) with `allowance` work
/// units and an edit limit of `limit` bytes.
fn step(
    s: &Session,
    before: &Map,
    after: &Map,
    primary: &[fantasymapcraft_format::Patch],
    allowance: u64,
    limit: usize,
) -> Result<Option<fantasymapcraft_engine::dependents::Step>, fantasymapcraft_engine::ToolError> {
    let next = after.max_id().unwrap().raw() + 1;
    let input = fantasymapcraft_engine::dependents::StepInput {
        before,
        after,
        primary,
        tool: "land.fill_polygon",
        ids: fantasymapcraft_engine::dependents::IdBlock { next, end: next + fantasymapcraft_engine::DEPENDENT_IDS },
        limit,
        packs: s.packs(),
        cancel: &CancelToken::new(),
        allowance,
    };
    fantasymapcraft_engine::dependents::run(fantasymapcraft_tools::scatter::adapt::dependents().as_ref(), input, &mut Default::default())
}

/// A ring of `n` points about (`x`, `y`): a crenellated coast, `r` map units out.
fn crenellated(x: f64, y: f64, r: f64, n: usize) -> Value {
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let per = n / 4;
    let mut points = Vec::with_capacity(n);
    for k in 0..4 {
        let ((ax, ay), (bx, by)) = (corners[k], corners[(k + 1) % 4]);
        for i in 0..per {
            let t = i as f64 / per as f64;
            let bump = if i % 2 == 0 { 0.0 } else { 0.4 };
            let (px, py) = (ax + (bx - ax) * t, ay + (by - ay) * t);
            points.push(json!([x + px * (r + bump), y + py * (r + bump)]));
        }
    }
    Value::Array(points)
}

/// P2-2: every read is charged to the step's one allowance before it is made, the sources'
/// geometry by its vertices: a small fill kept on a coast of many vertices, with too little left,
/// is switched off without building the coast, never re-arranged past the allowance.
#[test]
fn a_fill_reading_a_complex_coast_with_little_allowance_left_is_switched_off_not_run() {
    let mut s = symbol_session();
    call(&r(), &mut s, "land.fill_polygon", json!({"rings":[crenellated(200.0, 200.0, 180.0, 20_000)]})).unwrap();
    let fill = new_fill(&mut s, woods(json!([rect(150.0, 150.0, 190.0, 190.0)]), 3));
    let before = s.map().unwrap().clone();
    let (after, patches) = edited(&before, "land.fill_polygon", json!({"rings":[rect(500.0, 500.0, 520.0, 520.0)]}));
    let little = 6_000;
    let st = step(&s, &before, &after, &patches, little, fantasymapcraft_engine::EDIT_LIMIT).unwrap().expect("the fill is due");
    assert_eq!(st.not_adapted, vec![json!({"fill":fill,"reason":"budget"})], "{:?}", st.adapted);
    assert!(st.work <= little, "the work spent stays within the allowance: {}", st.work);
    // With room, the same fill is read and re-derived.
    let st = step(&s, &before, &after, &patches, fantasymapcraft_engine::dependents::WORK_ALLOWANCE, fantasymapcraft_engine::EDIT_LIMIT).unwrap();
    assert!(st.is_none_or(|st| st.not_adapted.is_empty()));
}

/// P2-3 (D117 (3)): when discovery runs out of work over many fills sharing their sources, the
/// fills it could not read are left as they stand, marked and named, and the edit goes ahead; it is refused only
/// when even storing those marks and their undo does not fit.
#[test]
fn fills_discovery_could_not_read_are_marked_and_the_edit_refused_only_when_that_does_not_fit() {
    let (mut s, _, _) = island();
    for k in 0..30 {
        call(&r(), &mut s, "route.draw", json!({"class":"trail","steps":[[300 + 2 * k, 300],[300 + 2 * k, 320]]})).unwrap();
    }
    let fills: Vec<u64> = (0..40u32)
        .map(|k| {
            new_fill(
                &mut s,
                woods(json!([rect(5.0 * f64::from(k % 8), 5.0 * f64::from(k / 8), 5.0 * f64::from(k % 8) + 4.0, 5.0 * f64::from(k / 8) + 4.0)]), u64::from(k)),
            )
        })
        .collect();
    let before = s.map().unwrap().clone();
    let (after, patches) = edited(&before, "land.fill_polygon", json!({"rings":[rect(500.0, 500.0, 520.0, 520.0)]}));
    // An allowance that runs out part way through discovery.
    let off = |allowance: u64| -> Vec<u64> {
        let st = step(&s, &before, &after, &patches, allowance, fantasymapcraft_engine::EDIT_LIMIT).unwrap().expect("fills are due");
        assert!(st.work <= allowance);
        st.not_adapted.iter().filter(|n| n["reason"] == json!("budget")).map(|n| n["fill"].as_u64().unwrap()).collect()
    };
    let allowance = (1..200).map(|k| k * 200).find(|&a| off(a).len() < fills.len()).expect("enough allowance reads some fills");
    let off = off(allowance);
    assert!(!off.is_empty() && off.len() < fills.len(), "some fills were read, the rest left: {off:?}");
    assert!(off.iter().all(|f| fills.contains(f)));
    // Storing those marks does not fit beside the edit: refused by name.
    let refused = step(&s, &before, &after, &patches, allowance, fantasymapcraft_engine::EDIT_HEADER + 2_000).unwrap_err();
    assert!(format!("{refused:?}").contains("too large to store together"), "{refused:?}");
}

/// P2-4, D117 (4): a re-arranging that moves nothing still says what it keeps where the fill
/// places none: every tree of a small fill pinned, a road drawn over them, the note names them
/// and why (on a road), and the outcome lists them.
#[test]
fn every_tree_pinned_under_a_new_road_is_said_though_nothing_moves() {
    let (mut s, _, _) = island();
    let mut fill = 0;
    for seed in 0..40 {
        let mut t = s.clone();
        let f = new_fill(&mut t, json!({"polygon":[rect(100.0, 146.0, 112.0, 154.0)],"mix":[{"slot":"terrain.hill"}],"spacing":8,"seed":seed}));
        if !instances(&t, f).is_empty() {
            (s, fill) = (t, f);
            break;
        }
    }
    assert_ne!(fill, 0, "a seed places a tree where the road goes");
    let trees: Vec<u64> = instances(&s, fill).into_keys().collect();
    call(&r(), &mut s, "object.transform", json!({"ids":trees,"flip":"toggle"})).unwrap();
    let pinned = instances(&s, fill);
    let out = call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    assert_eq!(instances(&s, fill), pinned, "nothing moves");
    let listed = &out.value["adapted"][0];
    assert_eq!(listed["fill"], json!(fill), "{}", out.value);
    assert!(!listed["orphaned"].as_array().unwrap().is_empty(), "{listed}");
    assert!(out.notices.iter().any(|m| m.english().contains("on a road") && trees.iter().any(|t| m.english().contains(&t.to_string()))), "{:?}", out.notices);
}

/// A forest's first tree, pinned by a mirror: what changes between a preview and its Keep.
fn pin_one(s: &mut Session, fill: u64) {
    let one = *instances(s, fill).keys().next().unwrap();
    call(&r(), s, "object.transform", json!({"ids":[one],"flip":"toggle"})).unwrap();
}

/// P2-5: `world.preview` shows what the land it previews would re-arrange, and its Keep commits
/// that; a pin made between them makes the Keep `base_changed`.
#[test]
fn a_world_preview_shows_what_it_rearranges_and_its_keep_is_bound_to_the_forest() {
    let mut s = symbol_session();
    let extent = s.map().unwrap().meta().extent;
    let ((x0, y0), (x1, y1)) = (extent.min().to_mu(), extent.max().to_mu());
    let span = (x1.0 - x0.0).max(y1.0 - y0.0);
    // Some land to begin with, so the forest stands somewhere before the new land comes.
    let (cx, cy) = ((x0.0 + x1.0) / 2.0, (y0.0 + y1.0) / 2.0);
    call(&r(), &mut s, "land.fill_polygon", json!({"rings":[rect(cx - span / 10.0, cy - span / 10.0, cx + span / 10.0, cy + span / 10.0)]})).unwrap();
    let fill = new_fill(&mut s, json!({"polygon":[rect(x0.0, y0.0, x1.0, y1.0)],"mix":[{"slot":"terrain.hill"}],"spacing":span / 40.0,"seed":2}));
    let ask = json!({"landmasses":2,"detail":1,"seed":1});
    let shown = call(&r(), &mut s, "world.preview", ask.clone()).unwrap().value;
    assert_eq!(shown["adapted"][0]["fill"], json!(fill), "the new land takes symbols: {}", shown["adapted"]);
    let mut keep = ask.clone();
    keep["stamp"] = shown["stamp"].clone();
    let mut later = s.clone();
    let kept = call(&r(), &mut s, "world.generate", keep.clone()).unwrap().value;
    assert_eq!(kept["adapted"][0]["digest"], shown["adapted"][0]["digest"], "the Keep re-arranges what was shown");
    pin_one(&mut later, fill);
    assert_eq!(call(&r(), &mut later, "world.generate", keep).unwrap_err().error, fantasymapcraft_engine::ToolError::BaseChanged);
}

/// P2-5: `land.outline_preview` likewise; a lock taken between it and its Keep makes the Keep
/// `base_changed`.
#[test]
fn an_outline_preview_shows_what_it_rearranges_and_its_keep_is_bound_to_the_forest() {
    let (mut s, _, _) = island();
    let lb = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Woods"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let mut ask = woods(json!([rect(0.0, 0.0, 300.0, 200.0)]), 4);
    ask["layer"] = json!(lb);
    ask["core"] = json!("world.terrain");
    let fill = new_fill(&mut s, ask);
    let sketch = json!({"sketch":[[230,30],[290,30],[290,170],[230,170]],"band":4,"seed":2});
    let shown = call(&r(), &mut s, "land.outline_preview", sketch.clone()).unwrap().value;
    assert_eq!(shown["adapted"][0]["fill"], json!(fill), "{}", shown);
    let mut keep = sketch.clone();
    keep["stamp"] = shown["stamp"].clone();
    let mut later = s.clone();
    let kept = call(&r(), &mut s, "land.outline", keep.clone()).unwrap().value;
    assert_eq!(kept["adapted"][0]["digest"], shown["adapted"][0]["digest"]);
    call(&r(), &mut later, "layer.set_locked", json!({"layer":lb,"on":true})).unwrap();
    assert_eq!(call(&r(), &mut later, "land.outline", keep).unwrap_err().error, fantasymapcraft_engine::ToolError::BaseChanged);
}

/// P2-5: `brush.preview` of a pond erased into the land under a forest shows what it re-arranges, its token commits
/// that, and binds the forest: a pin or a lock between them refuses the stroke with
/// `base_changed`.
#[test]
fn a_brush_preview_shows_what_it_rearranges_and_its_token_is_bound_to_the_forest() {
    let (mut s, land, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 9));
    let samples: Vec<Value> = circle(150.0, 150.0).iter().map(|p| json!({"t_ms":p.t_ms,"x":p.x,"y":p.y,"scale":0.5})).collect();
    // A pond erased out of the island: the stroke reads the island alone, not the forest, so only
    // the binding of what the forest reads ties its token to the forest.
    let pond = json!({
        "target": land,
        "brush": {"id":"land-rough","version":1},
        "mode": "remove",
        "input": {"device":"mouse","samples":samples},
    });
    let shown = call(&r(), &mut s, "brush.preview", pond.clone()).unwrap().value;
    assert_eq!(shown["adapted"][0]["fill"], json!(fill), "{}", shown);
    let mut keep = pond.clone();
    keep["preview_token"] = shown["preview_token"].clone();
    let (mut pinned, mut locked) = (s.clone(), s.clone());
    let kept = call(&r(), &mut s, "brush.stroke", keep.clone()).unwrap().value;
    assert_eq!(kept["adapted"][0]["digest"], shown["adapted"][0]["digest"], "{kept}");
    pin_one(&mut pinned, fill);
    // A lock takes no ids, so only the binding of what the forest reads catches it.
    let terrain = call(&r(), &mut locked, "object.describe", json!({"id":fill})).unwrap().value["layer"].as_u64().unwrap();
    call(&r(), &mut locked, "layer.set_locked", json!({"layer":terrain,"on":true})).unwrap();
    for (what, mut later) in [("a pin", pinned), ("a lock", locked)] {
        let e = call(&r(), &mut later, "brush.stroke", keep.clone()).unwrap_err().error;
        assert_eq!(e, fantasymapcraft_engine::ToolError::BaseChanged, "{what}");
    }
}

/// D117 (2): "re-arrange now" (`scatter.rederive`) holds a locked tree as adapting does, instead
/// of refusing, and says which: a road drawn through a frozen forest, a tree on it locked, the
/// forest derived again by hand.
#[test]
fn rearranging_now_holds_a_locked_tree_as_adapting_does() {
    let (mut s, _, _) = island();
    let mut ask = woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 21);
    ask["adapts"] = json!(false);
    let fill = new_fill(&mut s, ask);
    call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
    let mut on_road: Vec<(u64, f64)> = instances(&s, fill)
        .iter()
        .filter(|(_, (_, x, _))| (40.0..=160.0).contains(&x.point().to_mu().0.0))
        .map(|(&i, (_, x, _))| (i, (x.point().to_mu().1.0 - 150.0).abs()))
        .collect();
    on_road.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert!(on_road[0].1 < 1.0, "a tree stands on the road: {on_road:?}");
    let tree = on_road[0].0;
    let other = call(&r(), &mut s, "layer.add", json!({"core":"world.terrain","name":"Kept"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let s1 = moved_into(&s, tree, fantasymapcraft_doc::LayerId(id(other)));
    let mut s = reopened(s1.map().unwrap().with_locked(LayerTarget::Node(fantasymapcraft_doc::LayerId(id(other))), true).unwrap());
    let held = instances(&s, fill)[&tree];
    let out = call(&r(), &mut s, "scatter.rederive", json!({"fill":fill})).unwrap();
    assert_eq!(out.value["locked"], json!([tree]), "{}", out.value);
    assert!(out.notices.iter().any(|m| m.english().contains("locked") && m.english().contains(&tree.to_string())), "{:?}", out.notices);
    assert_eq!(instances(&s, fill)[&tree], held, "kept bit for bit");
    assert_eq!(near_row(&s, fill, 150.0, 1.0), 1, "every other tree made room");
}

/// An edit that moves nothing a fill reads (a layer shown or hidden) takes no dependent ids, so a
/// stroke's preview, which binds the ids it shows, is still kept after it (P1b-T2's "never when
/// only what it does not read changed"), adapting or not.
#[test]
fn a_brush_preview_survives_an_edit_that_moves_nothing_a_fill_reads() {
    let (mut s, land, _) = island();
    new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 9));
    let samples: Vec<Value> = circle(150.0, 150.0).iter().map(|p| json!({"t_ms":p.t_ms,"x":p.x,"y":p.y,"scale":0.5})).collect();
    let pond = json!({"target":land,"brush":{"id":"land-rough","version":1},"mode":"remove","input":{"device":"mouse","samples":samples}});
    let shown = call(&r(), &mut s, "brush.preview", pond.clone()).unwrap().value;
    call(&r(), &mut s, "layer.set_visible", json!({"core":"world.names","on":false})).unwrap();
    let mut keep = pond;
    keep["preview_token"] = shown["preview_token"].clone();
    let kept = call(&r(), &mut s, "brush.stroke", keep).unwrap().value;
    assert_eq!(kept["ids"], shown["ids"]);
}

/// V-2: a reorder alone is no cause. A locked forest is left stale when the road it made room
/// for moves away; unlocked, it waits for "re-arrange now". Two populated road layers swapped
/// (an edit that takes no dependent ids) must not make it due: what a source holds is compared
/// as a set, so the forest is neither re-arranged nor switched off for ids.
#[test]
fn reordering_road_layers_does_not_make_a_stale_forest_due() {
    let (mut s, _, _) = island();
    let add =
        |s: &mut Session, name: &str| call(&r(), s, "layer.add", json!({"core":"world.places","name":name})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let (a, b) = (add(&mut s, "Roads A"), add(&mut s, "Roads B"));
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 22));
    let mut first = road(150.0);
    first["layer"] = json!(a);
    let road_a = call(&r(), &mut s, "route.draw", first).unwrap().value["ids"]["object"].as_u64().unwrap();
    call(&r(), &mut s, "route.draw", json!({"class":"road","steps":[[300,300],[340,320]],"layer":b})).unwrap();
    assert_eq!(near_row(&s, fill, 150.0, 1.0), 0);
    let terrain = call(&r(), &mut s, "object.describe", json!({"id":fill})).unwrap().value["layer"].as_u64().unwrap();
    call(&r(), &mut s, "layer.set_locked", json!({"layer":terrain,"on":true})).unwrap();
    call(&r(), &mut s, "route.edit", json!({"id":road_a,"steps":[{"move":{"index":0,"x":300,"y":260}},{"move":{"index":1,"x":380,"y":260}}]})).unwrap();
    call(&r(), &mut s, "layer.set_locked", json!({"layer":terrain,"on":false})).unwrap();
    let stale = instances(&s, fill);
    let places = s.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().nodes.iter().position(|n| n.id.0.raw() == b).unwrap();
    let out = call(&r(), &mut s, "layer.move", json!({"layer":a,"to":places})).unwrap();
    assert!(out.value.get("not_adapted").is_none() && out.value.get("adapted").is_none(), "{}", out.value);
    assert!(area(&s, fill).adapts, "not switched off");
    assert_eq!(instances(&s, fill), stale, "a reorder moves nothing");
    // It was stale: "re-arrange now" still catches it up, filling where the road was.
    let caught = call(&r(), &mut s, "scatter.rederive", json!({"fill":fill})).unwrap().value;
    assert!(caught["created"].as_u64().unwrap() > 0, "{caught}");
}

/// A world whose one land region has a coast of about `n` vertices: a square 2,000 map units
/// across, its west shore a fine zigzag of most of the vertices, its east shore 4,000 of them
/// whatever `n` is; and a forest by the east shore.
fn long_coast(n: usize) -> (Session, u64, u64) {
    use fantasymapcraft_brush_model::{Entry, EntryContent, Outline, Owner, OwnerInterval, OwnerSpan, Painted};
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
    let (s, land, _) = island();
    let q = |x: f64, y: f64| GridPoint::from_mu(fantasymapcraft_base::Mu(x), fantasymapcraft_base::Mu(y)).unwrap();
    let east = 4000usize;
    let west = n - east;
    let mut ring = Vec::with_capacity(n);
    for i in 0..east {
        ring.push(q(2000.0 - (i % 2) as f64 * 2.0, 2000.0 * i as f64 / east as f64));
    }
    for i in 0..west {
        ring.push(q((i % 2) as f64 * 2.0, 2000.0 - 2000.0 * i as f64 / west as f64));
    }
    let limits = fantasymapcraft_base::Limits::default();
    let body = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget { max_vertices: 1 << 21, ..BooleanBudget::default() }).unwrap();
    let map = s.map().unwrap();
    let object = id(land);
    let mut content = map.object(object).unwrap().content().clone();
    let Payload::Painted { painted, .. } = &content.payload else { panic!("land") };
    let Some(EntryContent::Polygon(mut entry)) = painted.entries.first().map(Entry::to_content) else { panic!("a polygon fill") };
    let spans: Vec<Vec<OwnerSpan>> = body
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .enumerate()
                .map(|(k, &from)| OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry.id), segment: k as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    entry.body = body.clone();
    let outline = Outline::new(body, spans).unwrap();
    content.payload = Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries: vec![Entry::polygon(entry).unwrap()], outline } };
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let mut s = reopened(map.with_object(object, content, &mut bk).unwrap());
    let fill = new_fill(&mut s, woods(json!([rect(1700.0, 900.0, 1990.0, 1100.0)]), 5));
    (s, land, fill)
}

/// AD1c (design note §5): a coast eroded by a brush beside a forest re-arranges a window found by
/// the coast's chunks, read by its chunks, and what it reads and does is the same for a coast of
/// 15,000 vertices and one of 250,000: cells filled, instances matched, growths, grids and
/// vertices read.
#[test]
fn the_work_of_a_coast_edit_does_not_grow_with_the_coast() {
    let run = |n: usize| {
        let (mut s, land, fill) = long_coast(n);
        let vertices = match s.map().unwrap().object(id(land)).unwrap().payload() {
            Payload::Painted { painted, .. } => painted.outline.vertex_count(),
            _ => 0,
        };
        assert!(vertices + 100 >= n, "{vertices} vertices");
        let start = StrokeStart {
            target: StrokeTarget::Object(id(land)),
            brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
            mode: Mode::Remove,
            device: Device::Mouse,
            seed: None,
            roughness: None,
        };
        let ui = Authority::without_files(Caller::Ui);
        let mut stroke = StrokeSession::begin(&mut s, start, &ui).unwrap();
        for chunk in circle(1995.0, 1000.0).chunks(5) {
            stroke.push(&mut s, chunk).unwrap();
        }
        stroke.seal(&mut s).unwrap();
        let out = s.settle();
        let [fantasymapcraft_engine::Settled::Committed(c)] = &out[..] else { panic!("{out:?}") };
        let adapted = c.outcome.value["adapted"][0].clone();
        assert_eq!(adapted["fill"], json!(fill), "{}", c.outcome.value);
        assert_eq!(adapted["window"], json!("local"), "{adapted}");
        settled(&s, fill);
        let trees = instances(&s, fill).len() as u64;
        let matched = adapted["locality"]["matched"].as_u64().unwrap();
        assert!(matched > 0 && 2 * matched < trees, "the window is smaller than the forest: {matched} of {trees}");
        adapted["locality"].clone()
    };
    let (small, large) = (run(15_000), run(250_000));
    assert_eq!(small, large, "the window's work grew with the coast");
    assert!(small["vertices"].as_u64().unwrap() < 15_000, "{small}");
}

/// The two plain trees of fill `fill` closest together, and the map-unit offset that moves the
/// first to a map unit from the second.
fn closest_pair(s: &Session, fill: u64) -> (u64, u64, [f64; 2]) {
    let trees: Vec<(u64, [f64; 2])> = instances(s, fill)
        .into_iter()
        .filter(|(_, (_, _, p))| *p == Default::default())
        .map(|(i, (_, x, _))| {
            let (a, b) = x.point().to_mu();
            (i, [a.0, b.0])
        })
        .collect();
    let mut best = (f64::INFINITY, 0, 0);
    for (i, a) in trees.iter().enumerate().take(400) {
        for b in trees.iter().skip(i + 1).take(400) {
            let d = (a.1[0] - b.1[0]) * (a.1[0] - b.1[0]) + (a.1[1] - b.1[1]) * (a.1[1] - b.1[1]);
            if d < best.0 {
                best = (d, a.0, b.0);
            }
        }
    }
    let (pa, pb) = (trees.iter().find(|t| t.0 == best.1).unwrap().1, trees.iter().find(|t| t.0 == best.2).unwrap().1);
    (best.1, best.2, [pb[0] - pa[0] + 1.0, pb[1] - pa[1]])
}

/// D129: a hand edit re-arranges an adapting fill around it at once, in its own undo step (a
/// tree moved onto another removes it; a swap moves nothing else; deleting the moved tree lets
/// the other's place fill again); on a frozen fill each changes only the tree it touches.
#[test]
fn a_hand_edit_rearranges_an_adapting_fill_and_leaves_a_frozen_one() {
    for adapts in [true, false] {
        let (mut s, _, _) = island();
        let mut ask = woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 12);
        ask["adapts"] = json!(adapts);
        let fill = new_fill(&mut s, ask);
        let (a, b, by) = closest_pair(&s, fill);
        let slot_b = instances(&s, fill)[&b].0;
        let only = |before: &BTreeMap<u64, (fantasymapcraft_doc::SlotKey, fantasymapcraft_doc::Xform, fantasymapcraft_doc::PlacementOverrides)>,
                    after: &BTreeMap<u64, (fantasymapcraft_doc::SlotKey, fantasymapcraft_doc::Xform, fantasymapcraft_doc::PlacementOverrides)>,
                    touched: u64| {
            let keys = |m: &BTreeMap<u64, _>| m.keys().copied().filter(|&k| k != touched).collect::<Vec<u64>>();
            keys(before) == keys(after) && keys(before).iter().all(|k| before[k] == after[k])
        };
        let (before, h0) = (instances(&s, fill), hash(&s));
        let out = call(&r(), &mut s, "object.transform", json!({"ids":[a],"move_by":by})).unwrap().value;
        let moved = instances(&s, fill);
        if adapts {
            assert!(!moved.contains_key(&b), "the tree moved onto is removed at once: {out}");
            assert_eq!(out["adapted"][0]["fill"], json!(fill));
            settled(&s, fill);
            call(&r(), &mut s, "history.undo", json!({})).unwrap();
            assert!(hash(&s) == h0 && instances(&s, fill) == before, "one undo takes back the move and what it removed");
            call(&r(), &mut s, "history.redo", json!({})).unwrap();
        } else {
            assert!(only(&before, &moved, a) && out.get("adapted").is_none(), "a frozen fill changes only the tree moved: {out}");
        }
        // A swap on its fresh place moves nothing else, either way.
        let mountain = |o: u64| {
            matches!(s.map().unwrap().object(id(o)).unwrap().payload(),
                Payload::Instance { choice: fantasymapcraft_doc::SymbolChoice::Slot { slot, .. }, .. } if slot.as_str() == "terrain.mountain")
        };
        let other = *instances(&s, fill).iter().find(|(k, (_, _, p))| **k != a && *p == Default::default() && mountain(**k)).unwrap().0;
        let before = instances(&s, fill);
        call(&r(), &mut s, "symbol.swap", json!({"ids":[other],"item":"mountain-b"})).unwrap();
        assert!(only(&before, &instances(&s, fill), other), "a swap moves nothing else");
        // The moved tree deleted: adapting, the place it took fills again.
        let before = instances(&s, fill);
        call(&r(), &mut s, "object.delete", json!({"ids":[a]})).unwrap();
        let after = instances(&s, fill);
        let refilled = after.values().any(|(slot, _, p)| *slot == slot_b && !p.tombstone);
        if adapts {
            assert!(refilled, "the other tree's place fills again at once");
            settled(&s, fill);
        } else {
            assert!(only(&before, &after, a) && after[&a].2.tombstone, "a frozen fill only leaves the tombstone");
        }
    }
}

/// Review finding 1: a forest by the long straight shore of land painted as a polygon (its
/// rounded corners each a chunk of their own, each side one edge between two of them) follows a
/// road drawn along it, as deriving it whole gives.
#[test]
fn a_forest_on_a_long_straight_shore_follows_a_road_drawn_along_it() {
    let mut s = crate::symbol_session();
    let corner = |cx: f64, cy: f64, start: f64| -> Vec<[f64; 2]> {
        (0..8)
            .map(|k| {
                let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(start + f64::from(k) / 28.0);
                [cx + 40.0 * cos, cy + 40.0 * sin]
            })
            .collect()
    };
    let ring = [corner(1732.0, 60.0, 0.75), corner(1732.0, 1732.0, 0.0), corner(60.0, 1732.0, 0.25), corner(60.0, 60.0, 0.5)].concat();
    call(&r(), &mut s, "land.fill_polygon", json!({ "rings": [ring] })).unwrap();
    let fill = new_fill(&mut s, woods(json!([rect(700.0, 0.0, 1100.0, 500.0)]), 8));
    settled(&s, fill);
    let out = call(&r(), &mut s, "route.draw", json!({"class":"road","steps":[[650, 70],[1150, 75]]})).unwrap().value;
    assert_eq!(out["adapted"][0]["window"], json!("local"), "{out}");
    settled(&s, fill);
}

/// Review finding 2, as ruled: a window works only on a settled fill (`FillArea::settled`), and
/// a fill that may not be settled derives whole on its next adapting edit, then settles: one
/// stored without the marker (an older build), one whose footprints changed (a digest that no
/// longer matches), and one a lock left as it was and then unlocked (the unlock moves nothing).
#[test]
fn an_unsettled_fill_derives_whole_once_then_in_windows() {
    let (mut s, _, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 400.0, 400.0)]), 14));
    let marker = |s: &Session| area(s, fill).settled;
    assert!(marker(&s).is_some(), "a new fill is settled");
    let with_marker = |s: &Session, m: Option<u64>| {
        let map = s.map().unwrap();
        let mut content = map.object(id(fill)).unwrap().content().clone();
        if let Payload::FillArea(f) = &mut content.payload {
            f.settled = m;
        }
        let mut bk = Bookkeeping::default();
        bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
        reopened(map.with_object(id(fill), content, &mut bk).unwrap())
    };
    let window = |out: &Value| (out["adapted"][0]["window"].as_str().unwrap_or("").to_owned(), out["adapted"][0]["locality"]["fallback"].clone());
    let unsettled = (String::from("whole"), json!("unsettled"));
    let current = marker(&s);
    for (what, m, y) in [("stored before the marker", None, 150.0), ("footprints changed", current.map(|d| d ^ 1), 100.0)] {
        let mut t = with_marker(&s, m);
        let out = call(&r(), &mut t, "route.draw", road(y)).unwrap().value;
        assert_eq!(window(&out), unsettled, "{what}: {out}");
        assert_eq!(marker(&t), current, "{what}: settled again");
        let out = call(&r(), &mut t, "route.draw", road(y - 40.0)).unwrap().value;
        assert_eq!(window(&out).0, "local", "{what}: then in windows");
        settled(&t, fill);
    }
    // A lock: the forest's layer locked, a road drawn (the forest left as it was), unlocked.
    let terrain = call(&r(), &mut s, "object.describe", json!({"id":fill})).unwrap().value["layer"].as_u64().unwrap();
    call(&r(), &mut s, "layer.set_locked", json!({"layer":terrain,"on":true})).unwrap();
    let out = call(&r(), &mut s, "route.draw", road(30.0)).unwrap().value;
    assert_eq!(out["not_adapted"][0]["reason"], json!("locked"), "{out}");
    let stale = instances(&s, fill);
    let out = call(&r(), &mut s, "layer.set_locked", json!({"layer":terrain,"on":false})).unwrap().value;
    assert!(out.get("adapted").is_none() && instances(&s, fill) == stale, "unlocking moves nothing: {out}");
    assert_eq!(marker(&s), None, "unlocked, the forest is no longer settled");
    // The next edit, far from the first road, derives it whole: it follows that road too.
    let out = call(&r(), &mut s, "route.draw", road(170.0)).unwrap().value;
    assert_eq!(window(&out), unsettled, "{out}");
    assert_eq!(near_row(&s, fill, 30.0, 1.0), 0, "it caught up with the road drawn while it was locked");
    settled(&s, fill);
}

/// `map` with object `o`'s content changed by `f`.
fn with_content(map: &Map, o: u64, f: impl FnOnce(&mut fantasymapcraft_doc::ObjectContent)) -> (Map, fantasymapcraft_format::Patch) {
    let mut content = map.object(id(o)).unwrap().content().clone();
    f(&mut content);
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    (map.with_object(id(o), content.clone(), &mut bk).unwrap(), fantasymapcraft_format::Patch::ObjectReplace { id: id(o), content })
}

/// The settled fills an edit made stale, as `map`'s step marks them.
fn stale_marked(st: &fantasymapcraft_engine::dependents::Step, fill: u64) -> bool {
    st.patches.iter().any(|p| {
        matches!(p, fantasymapcraft_format::Patch::ObjectReplace { id: i, content } if *i == id(fill) && matches!(&content.payload, Payload::FillArea(f) if f.settled.is_none()))
    })
}

/// Codex verify finding 1, as ruled: an unlock never suppresses a derivation that what a fill
/// reads makes due. One edit unlocks a tree of fill B and grows the realm fill A takes its area
/// from; B takes A's area, C takes B's. A changes shape, so B is due though nothing it reads
/// changed directly: it derives, whole (it is stale), and C, which reads B, follows. An unlock
/// alone still only marks B, moving nothing; so it does for a fill in a cycle that is not due.
#[test]
fn an_unlock_beside_an_upstream_change_still_derives_and_its_downstream_follows() {
    let (mut s, _, _) = island();
    let rings = |x: f64| json!([[[0, 0], [x, 0], [x, 200], [0, 200]]]);
    let realm =
        call(&r(), &mut s, "realm.draw", json!({"name":"West","colour":"realm_1","rings":rings(100.0)})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let follow = |s: &mut Session, of: u64, seed: u64| new_fill(s, json!({"object":of,"mix":[{"slot":"terrain.hill"}],"spacing":8,"seed":seed}));
    let a = follow(&mut s, realm, 1);
    let b = follow(&mut s, a, 2);
    let c = follow(&mut s, b, 3);
    let tree = *instances(&s, b).keys().next().unwrap();
    let (locked, _) = with_content(s.map().unwrap(), tree, |c| c.locked = true);
    let mut wider = s.clone();
    let grown =
        call(&r(), &mut wider, "realm.draw", json!({"name":"East","colour":"realm_2","rings":rings(150.0)})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let intent = wider.map().unwrap().object(id(grown)).unwrap().payload().clone();
    let (unlocked, unlock) = with_content(&locked, tree, |c| c.locked = false);
    let (after, grow) = with_content(&unlocked, realm, |c| {
        if let (Payload::Realm(r), Payload::Realm(w)) = (&mut c.payload, &intent) {
            r.intent = w.intent.clone();
        }
    });
    let all = fantasymapcraft_engine::dependents::WORK_ALLOWANCE;
    let st = step(&s, &locked, &after, &[grow, unlock.clone()], all, fantasymapcraft_engine::EDIT_LIMIT).unwrap().expect("the fills are due");
    let adapted: Vec<Value> = st.adapted.iter().map(|x| x["fill"].clone()).collect();
    assert_eq!(adapted, vec![json!(a), json!(b), json!(c)], "B derives and C follows: {:?}", st.adapted);
    assert_eq!(st.adapted[1]["window"], json!("whole"), "B is stale: {}", st.adapted[1]);
    assert!(st.not_adapted.is_empty(), "{:?}", st.not_adapted);
    // The unlock alone marks B and moves nothing.
    let st = step(&s, &locked, &unlocked, &[unlock], all, fantasymapcraft_engine::EDIT_LIMIT).unwrap().expect("B is marked");
    assert!(st.adapted.is_empty() && st.not_adapted.is_empty() && stale_marked(&st, b), "{:?}", st.patches);
    assert!(st.patches.iter().all(|p| matches!(p, fantasymapcraft_format::Patch::ObjectReplace { id: i, .. } if *i == id(b))), "nothing moves");
    // So it does for a member of a cycle that can carry a change (X's area is the realm's; X and
    // Y keep off each other's layer, linked by hand, as no command closes it) when none is due.
    let layer =
        |s: &mut Session, name: &str| call(&r(), s, "layer.add", json!({"core":"world.terrain","name":name})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let (lx, ly) = (layer(&mut s, "X"), layer(&mut s, "Y"));
    new_fill(&mut s, json!({"object":realm,"mix":[{"slot":"terrain.hill"}],"spacing":8,"core":"world.terrain","layer":lx,"avoid":[{"layer":ly}]}));
    let y = new_fill(&mut s, json!({"polygon":[rect(120.0, 0.0, 180.0, 200.0)],"mix":[{"slot":"terrain.hill"}],"spacing":8,"core":"world.terrain","layer":ly}));
    let (cycle, _) = with_content(s.map().unwrap(), y, |c| {
        if let Payload::FillArea(f) = &mut c.payload {
            f.sources.push(fantasymapcraft_doc::FillSource { role: SourceRole::Avoid, of: SourceRef::Layer(fantasymapcraft_doc::LayerId(id(lx))) });
            f.sources.sort();
        }
    });
    let tree = *instances(&s, y).keys().next().unwrap();
    let (locked, _) = with_content(&cycle, tree, |c| c.locked = true);
    let (unlocked, unlock) = with_content(&locked, tree, |c| c.locked = false);
    let st = step(&s, &locked, &unlocked, &[unlock], all, fantasymapcraft_engine::EDIT_LIMIT).unwrap().expect("Y is marked");
    assert!(st.adapted.is_empty() && st.not_adapted.is_empty() && stale_marked(&st, y), "{:?}", st.patches);
}

/// A fill never says that it keeps off names while its trees stay on them: a link to a layer of names is refused, and a fill made
/// with one says that it does not count.
#[test]
fn a_fill_keeps_off_names_by_a_setting_and_not_by_their_layer() {
    let (mut s, _, _) = island();
    let fill = new_fill(&mut s, woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 7));
    let before = s.map().unwrap().semantic_hash();
    let label = json!({"text":"Harrowmere","style":"names.default","anchor":{"point":[100,100]}});
    call(&r(), &mut s, "label.add", label).unwrap();
    let layer = call(&r(), &mut s, "layer.add", json!({"core":"world.names","name":"Towns"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let named = s.map().unwrap().semantic_hash();
    assert_ne!(before, named);
    for of in [json!({"core":"world.names"}), json!({"layer":layer})] {
        let refused = call(&r(), &mut s, "scatter.link", json!({"fill":fill,"role":"avoid","of":of})).unwrap_err();
        assert!(refused.error.to_string().contains("names"), "{}", refused.error);
    }
    let refused = call(&r(), &mut s, "scatter.link", json!({"fill":fill,"role":"avoid","of":{"core":"world.paper"}})).unwrap_err();
    assert!(refused.error.to_string().contains("Paper"), "nor a layer that holds nothing with an area: {}", refused.error);
    assert_eq!(s.map().unwrap().semantic_hash(), named, "nothing was linked");
    let mut ask = woods(json!([rect(0.0, 0.0, 200.0, 200.0)]), 8);
    ask["avoid"] = json!([{"core":"world.names"}]);
    let out = call(&r(), &mut s, "scatter.fill", ask).unwrap();
    assert!(out.notices.iter().any(|n| n.english().contains("clear of names") && n.english().contains("`places`")), "{:?}", out.notices);
}

/// Another's pack, as somebody's map may use: a mountain, and a town as large as `town` says.
fn annas_with(town: i64) -> fantasymapcraft_pack::Pack {
    desert(DESERT, town)
}

/// The first lines of the pack `id`, in the format of ours or, where its id has a dot, of others', and what more a pack of others has.
fn desert_toml(id: &str, version: u32) -> String {
    let theirs = "authors = [\"Anna\"]\nmade = \"code\"\nsymbol_palettes = { world = \"development\" }\n";
    let (format, more) = if id.contains('.') { (3, theirs) } else { (1, "") };
    format!(
        "format = {format}\nid = \"{id}\"\nversion = {version}\nname = \"Desert\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\narea_slots = [\"terrain.mountain\"]\n{more}"
    )
}

/// A drawing of `dev-world`'s as the pack `id` has it: without its lines in one of others, which has outlines instead.
fn as_theirs(id: &str, symbol: &str) -> String {
    let parts: Vec<&str> = symbol.split("\n[[parts]]").filter(|part| !id.contains('.') || !part.contains("\nline = ")).collect();
    parts.join("\n[[parts]]")
}

/// A pack of that called `id`: one of ours, if that has no dot.
fn desert(id: &str, town: i64) -> fantasymapcraft_pack::Pack {
    let sized = include_str!("../../packs/dev-world/symbols/town.toml").replace("default_size = 2048", &format!("default_size = {town}"));
    let (sized, mountain) = (as_theirs(id, &sized), as_theirs(id, include_str!("../../packs/dev-world/symbols/mountain-a.toml")));
    let manifest = desert_toml(id, 1);
    let mut files: Vec<(&str, &[u8])> =
        vec![("pack.toml", manifest.as_bytes()), ("symbols/mountain-a.toml", mountain.as_bytes()), ("symbols/town.toml", sized.as_bytes())];
    files.extend(id.contains('.').then_some(DEVELOPMENT_PALETTE));
    fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

const DEVELOPMENT_PALETTE: (&str, &[u8]) = ("palettes/development.toml", include_bytes!("../../packs/dev-world/palettes/development.toml"));

pub(super) fn annas() -> fantasymapcraft_pack::Pack {
    annas_with(2048)
}

/// A later version of that [`desert`], whose record says that its mountain is the one of version 1, and its mountain `size` large.
fn later(id: &str, version: u32, size: i64) -> fantasymapcraft_pack::Pack {
    use fantasymapcraft_pack::Sha256;
    let mountain = include_str!("../../packs/dev-world/symbols/mountain-a.toml").replace("default_size = 6144", &format!("default_size = {size}"));
    let mountain = as_theirs(id, &mountain);
    let manifest = desert_toml(id, version);
    let was = Sha256(desert(id, 2048).content_hash());
    if id.contains('.') {
        let history = format!("[[earlier]]\nversion = 1\ncontent_hash = \"{was}\"\nsame = [\"mountain-a\"]\n");
        let files: [(&str, &[u8]); 4] =
            [("pack.toml", manifest.as_bytes()), ("symbols/mountain-a.toml", mountain.as_bytes()), ("history.toml", history.as_bytes()), DEVELOPMENT_PALETTE];
        return fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
    }
    let mut ledger = format!("[[earlier]]\nversion = 1\ncontent_hash = \"{}\"\n", was);
    for (path, text, since) in [("pack.toml", &manifest, ""), ("symbols/mountain-a.toml", &mountain, "since = 1\n")] {
        ledger += &format!(
            "\n[[entry]]\npath = \"{path}\"\nsha256 = \"{}\"\nlicence = \"CC0-1.0\"\nauthors = [\"FantasyMapCraft contributors\"]\nkind = \"authored\"\nrevision = 1\n{since}receipt = {{ id = 1, on = \"2026-12-22\" }}\nmethod = \"Written for this test\"\n",
            Sha256::of(text.as_bytes())
        );
    }
    let files = [("pack.toml", manifest.as_bytes()), ("symbols/mountain-a.toml", mountain.as_bytes()), ("ledger.toml", ledger.as_bytes())];
    fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

/// `s`, its map and history kept, in a program that has Anna's pack or has not.
pub(super) fn with_annas(s: Session, here: bool) -> Session {
    with_theirs(s, here.then(annas))
}

fn with_theirs(s: Session, theirs: impl IntoIterator<Item = fantasymapcraft_pack::Pack>) -> Session {
    let ours = [fantasymapcraft_engine::looks::development_pack().unwrap(), fantasymapcraft_tools::packs::dev_world_pack().unwrap()];
    s.with_packs(ours.into_iter().chain(theirs))
}

pub(super) const DESERT: &str = "anna.desert";

/// A fill that waits is told apart from one there was no work left for, though discovery could not read it.
#[test]
fn a_fill_that_waits_is_kept_when_the_edits_work_runs_out() {
    let mut s = with_annas(island().0, true);
    let theirs = json!({"polygon":[rect(0.0, 0.0, 90.0, 200.0)],"mix":[{"item":"mountain-a","pack":DESERT}],"spacing":8,"seed":3});
    let fill = new_fill(&mut s, theirs);
    let ours = new_fill(&mut s, woods(json!([rect(110.0, 0.0, 200.0, 200.0)]), 4));
    let s = with_annas(s, false);
    let before = s.map().unwrap().clone();
    let (after, patches) = edited(&before, "land.fill_polygon", json!({"rings":[rect(500.0, 500.0, 520.0, 520.0)]}));
    let st = step(&s, &before, &after, &patches, 0, fantasymapcraft_engine::EDIT_LIMIT).unwrap().expect("nothing could be read");
    let why = |f: u64| st.not_adapted.iter().find(|n| n["fill"] == json!(f)).unwrap()["reason"].clone();
    assert_eq!((why(fill), why(ours)), (json!("pack"), json!("budget")));
    let written = |f: u64| {
        st.patches.iter().find_map(|p| match p {
            fantasymapcraft_format::Patch::ObjectReplace { id: i, content } if *i == id(f) => Some(content.payload.clone()),
            _ => None,
        })
    };
    assert!(matches!(written(fill), Some(Payload::FillArea(f)) if f.adapts && f.settled.is_none()));
    assert!(matches!(written(ours), Some(Payload::FillArea(f)) if f.adapts && f.settled.is_none()));
}

/// What another pack could put right waits: a drawing of which only another version is here, of a pack somebody else made, as that never
/// speaks for it, and of ours one on which two versions disagree. What none could put right ends as it did, and says what is wrong.
#[test]
fn only_what_a_pack_could_put_right_waits() {
    let ours = "desert";
    let mut s = with_theirs(island().0, [annas(), desert(ours, 2048)]);
    let hers = new_fill(&mut s, json!({"polygon":[rect(0.0, 0.0, 200.0, 200.0)],"mix":[{"item":"mountain-a","pack":DESERT}],"spacing":8,"seed":3}));
    let out = call(&r(), &mut with_theirs(s.clone(), [later(DESERT, 2, 6144)]), "route.draw", road(150.0)).unwrap();
    let said = out.notices.iter().map(|n| n.english()).collect::<Vec<_>>().join(" ");
    assert!(out.value["not_adapted"][0]["fill"] == json!(hers) && said.contains("not known to be the same drawing"), "{} {said}", out.value);

    let mut s = with_theirs(island().0, [desert(ours, 2048)]);
    let mix = json!([{"item":"mountain-a","pack":ours}]);
    let fill = new_fill(&mut s, json!({"polygon":[rect(0.0, 0.0, 200.0, 200.0)],"mix":mix,"spacing":8,"seed":3}));
    let drawn = |s: &Session, theirs: Vec<fantasymapcraft_pack::Pack>| {
        let mut s = with_theirs(s.clone(), theirs);
        let out = call(&r(), &mut s, "route.draw", road(150.0)).unwrap();
        (area(&s, fill).adapts, out.value["not_adapted"][0]["reason"].clone(), out.notices.iter().map(|n| n.english()).collect::<Vec<_>>().join(" "))
    };
    let (adapts, reason, said) = drawn(&s, vec![later(ours, 2, 6144), later(ours, 3, 9000)]);
    assert!(adapts && reason == json!("pack") && said.contains("disagree"), "{reason} {said}");
    let (adapts, reason, _) = drawn(&s, vec![later(ours, 2, 6144)]);
    assert!(adapts && reason.is_null(), "one of them alone draws it: {reason}");
    // The very pack is here, and has no such symbol.
    let (map, _) = with_content(s.map().unwrap(), fill, |c| {
        if let Payload::FillArea(f) = &mut c.payload
            && let fantasymapcraft_doc::SymbolChoice::Pinned { symbol, .. } = &mut f.mix[0].symbol
        {
            *symbol = fantasymapcraft_doc::RefId::new("nowhere").unwrap();
        }
    });
    let (adapts, reason, said) = drawn(&reopened(map), vec![desert(ours, 2048)]);
    assert!(!adapts && reason == json!("failed") && said.contains("nowhere"), "{reason} {said}");
}

/// A map opened without one of its packs loses nothing (D328): a fill with a drawing of that pack stays as it stands while the map is
/// edited about it, goes on adapting, and says so once. With the pack here again the next edit near it arranges it for all that
/// changed meanwhile. Undo and redo without the pack give back exactly what stood.
#[test]
fn a_fill_whose_pack_is_not_here_waits_for_it() {
    let (s, _, _) = island();
    let mut s = with_annas(s, true);
    let mix = json!([{"item":"mountain-a","pack":"anna.desert"},{"slot":"terrain.hill"}]);
    let fill = new_fill(&mut s, json!({"polygon":[rect(0.0, 0.0, 200.0, 200.0)],"mix":mix,"spacing":8,"seed":3}));
    let other = new_fill(&mut s, json!({"polygon":[rect(0.0, 110.0, 200.0, 200.0)],"mix":mix,"spacing":12,"seed":4}));
    let (stood, was) = (instances(&s, fill), s.map().unwrap().semantic_hash());

    let mut s = with_annas(s, false);
    let mut told = Vec::new();
    let mut hashes = vec![was];
    for y in [150.0, 30.0] {
        let out = call(&r(), &mut s, "route.draw", road(y)).unwrap();
        let waits = out.value["not_adapted"].as_array().unwrap();
        assert!(waits.iter().any(|n| n["fill"] == json!(fill)) && waits.iter().all(|n| n["reason"] == json!("pack")), "{}", out.value);
        assert!(out.value.get("adapted").is_none(), "{}", out.value);
        told.extend(out.notices.iter().map(|n| n.english()).filter(|n| n.contains("anna.desert")));
        hashes.push(s.map().unwrap().semantic_hash());
    }
    assert_eq!(told.len(), 1, "said once, for both fills and both roads: {told:?}");
    // One of it deleted by hand is gone, as ever.
    let one = *stood.iter().find(|(_, (_, x, _))| (x.point().to_mu().1.0 - 90.0).abs() < 10.0).unwrap().0;
    call(&r(), &mut s, "object.delete", json!({"ids":[one]})).unwrap();
    assert!(area(&s, fill).adapts && area(&s, other).adapts, "never switched off");
    let kept = |s: &Session| instances(s, fill).into_iter().filter(|(i, _)| *i != one).collect::<BTreeMap<_, _>>();
    assert_eq!(kept(&s), stood.iter().filter(|(i, _)| **i != one).map(|(i, x)| (*i, *x)).collect(), "it stays as it stands");
    assert!(near_row(&s, fill, 150.0, 1.0) > 0, "on the road that came too");

    let mut back = s.clone();
    call(&r(), &mut back, "history.undo", json!({})).unwrap();
    for h in hashes.iter().rev().skip(1) {
        call(&r(), &mut back, "history.undo", json!({})).unwrap();
        assert_eq!(back.map().unwrap().semantic_hash(), *h);
    }
    for h in &hashes[1..] {
        call(&r(), &mut back, "history.redo", json!({})).unwrap();
        assert_eq!(back.map().unwrap().semantic_hash(), *h);
    }

    // The pack is here again: an edit by the one road makes room on both.
    let mut s = with_annas(s, true);
    let out = call(&r(), &mut s, "route.draw", json!({"class":"trail","steps":[[20,170],[60,180]]})).unwrap().value;
    assert!(out.get("not_adapted").is_none() && out["adapted"].as_array().unwrap().iter().any(|a| a["fill"] == json!(fill)), "{out}");
    for (fill, y) in [(fill, 150.0), (fill, 30.0), (other, 150.0)] {
        assert_eq!(near_row(&s, fill, y, 1.0), 0, "fill {fill} is off the road at {y}");
        settled(&s, fill);
    }
    assert!(instances(&s, fill).get(&one).is_none_or(|(_, _, p)| p.tombstone), "what was deleted by hand stays away");
}

/// What a fill keeps off may lack its drawing: the fill cannot make room for it then, and does once the pack is here, by the first edit
/// near the fill, also one far from what it had stood on.
#[test]
fn a_fill_gets_off_a_town_far_larger_than_any_drawing_here() {
    // Beside the fill, and reaching into it.
    let large = || Some(annas_with(720 * 1024));
    let mut s = with_theirs(island().0, large());
    let mut wide = woods(json!([rect(-900.0, 100.0, 900.0, 200.0)]), 3);
    (wide["keep_on_land"], wide["avoid"]) = (json!(false), json!([{"core":"world.places"}]));
    let fill = new_fill(&mut s, wide);
    let room = |s: &Session| points(s, fill).iter().filter(|p| p[0].abs() < 35.0 && p[1] > 190.0).count();
    assert!(room(&s) > 0);
    call(&r(), &mut s, "symbol.place", json!({"item":"town","pack":DESERT,"x":0,"y":365,"core":"world.places"})).unwrap();
    assert_eq!(room(&s), 0, "it keeps off the town");
    let trail = |x: i32, y: i32| json!({"class":"trail","steps":[[x,y],[x + 40,y]]});
    let mut s = with_annas(s, false);
    let across = call(&r(), &mut s, "route.draw", trail(-20, 190)).unwrap().value["ids"]["object"].clone();
    call(&r(), &mut s, "object.delete", json!({"ids":[across]})).unwrap();
    assert!(room(&s) > 0, "nothing tells it what the town takes");
    let mut s = with_theirs(s, large());
    call(&r(), &mut s, "route.draw", trail(850, 120)).unwrap();
    assert_eq!(room(&s), 0, "off the town again");
    settled(&s, fill);
}

/// Looking after obstacles far away costs an edit no more for their being of many kinds: with every pack here it takes the work it
/// took, and the fill beside it goes on adapting within just that.
#[test]
fn many_kinds_far_away_take_no_work_from_an_edit() {
    let manifest = "format = 1\nid = \"many-kinds\"\nversion = 1\nname = \"Many kinds\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
    let town = include_str!("../../packs/dev-world/symbols/town.toml");
    let kinds: Vec<(String, String)> = (0..120).map(|k| (format!("symbols/t{k}.toml"), town.replace("id = \"town\"", &format!("id = \"t{k}\"")))).collect();
    let files: Vec<(&str, &[u8])> =
        std::iter::once(("pack.toml", manifest.as_bytes())).chain(kinds.iter().map(|(path, text)| (path.as_str(), text.as_bytes()))).collect();
    let pack = fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
    let work = |of: &dyn Fn(i32) -> i32| {
        let mut s = with_theirs(island().0, [pack.clone()]);
        let fill = new_fill(&mut s, woods(json!([rect(-30.0, 0.0, 50.0, 50.0)]), 3));
        for k in 0..120 {
            let at = json!({"item":format!("t{}", of(k)),"pack":"many-kinds","x":-900 + 5 * k,"y":-900,"core":"world.places"});
            call(&r(), &mut s, "symbol.place", at).unwrap();
        }
        let before = s.map().unwrap().clone();
        let (after, patches) = edited(&before, "land.fill_polygon", json!({"rings":[rect(-30.0, 0.0, 10.0, 50.0)]}));
        let st = |allowance| step(&s, &before, &after, &patches, allowance, fantasymapcraft_engine::EDIT_LIMIT).unwrap().expect("the fill is due");
        let took = st(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).work;
        assert_eq!(st(took).adapted[0]["fill"], json!(fill), "it fits in what it takes");
        took
    };
    assert_eq!(work(&|k| k), work(&|_| 0), "each of another kind, or all of one");
}

/// The same of a town no larger than ours, which the fill had stood off.
#[test]
fn a_fill_gets_off_a_town_whose_pack_comes_back() {
    let (s, _, _) = island();
    let mut s = with_annas(s, true);
    // Wide enough that an edit at its one end is worked out there alone.
    let mut wide = woods(json!([rect(-900.0, 100.0, 900.0, 200.0)]), 3);
    (wide["keep_on_land"], wide["avoid"]) = (json!(false), json!([{"core":"world.places"}]));
    let fill = new_fill(&mut s, wide);
    let inside = |p: &[f64; 2]| (30.0..70.0).contains(&p[0]) && (140.0..170.0).contains(&p[1]);
    let [x, y] = points(&s, fill).into_iter().find(inside).unwrap();
    call(&r(), &mut s, "symbol.place", json!({"item":"town","pack":"anna.desert","x":x,"y":y,"core":"world.places"})).unwrap();
    let near = |s: &Session| points(s, fill).iter().filter(|p| (p[0] - x).abs() < 1.0 && (p[1] - y).abs() < 1.0).count();
    assert_eq!(near(&s), 0, "it keeps off the town");
    settled(&s, fill);

    let mut s = with_annas(s, false);
    let trail = call(&r(), &mut s, "route.draw", json!({"class":"trail","steps":[[20,y],[80,y]]})).unwrap().value["ids"]["object"].clone();
    call(&r(), &mut s, "object.delete", json!({"ids":[trail]})).unwrap();
    assert!(near(&s) > 0, "nothing tells it what the town takes");
    settled(&s, fill);

    let mut s = with_annas(s, true);
    let far = |y: i32| json!({"class":"trail","steps":[[850,y],[890,y]]});
    call(&r(), &mut s, "route.draw", far(120)).unwrap();
    assert_eq!(near(&s), 0, "off the town again");
    settled(&s, fill);
    let out = call(&r(), &mut s, "route.draw", far(180)).unwrap().value;
    assert_eq!(out["adapted"][0]["window"], json!("local"), "and settled: {out}");
}
