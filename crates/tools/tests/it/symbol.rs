use super::*;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, Payload, PlacementOverrides, SlotKey, SymbolChoice, Xform};
use fantasymapcraft_engine::{ParamType, ToolError};
use fantasymapcraft_pack::{ItemId, Pack, resolve};
use fantasymapcraft_tools::symbol::{PlaceSymbol, item_ref, pack_key, pack_ref, slot_of, slot_ref};
use fantasymapcraft_tools::transform::Transform;

fn payload(s: &Session, raw: u64) -> (SymbolChoice, Xform) {
    match s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
        Payload::Instance { choice, xform, .. } => (choice.clone(), *xform),
        other => panic!("not an instance: {other:?}"),
    }
}

#[test]
fn every_pack_symbol_id_round_trips_through_the_document() {
    let packs = [fantasymapcraft_tools::packs::dev_world_pack().unwrap(), fantasymapcraft_engine::looks::development_pack().unwrap()];
    let mut seen = 0;
    for pack in &packs {
        let key = pack_key(&pack_ref(pack).unwrap()).unwrap();
        assert_eq!(resolve(&key, packs.iter()).unwrap().key(), pack.key());
        for symbol in pack.symbols() {
            assert_eq!(&slot_of(&slot_ref(symbol.slot()).unwrap()).unwrap(), symbol.slot());
            assert_eq!(&ItemId::new(item_ref(symbol.id()).unwrap().as_str()).unwrap(), symbol.id());
            seen += 1;
        }
    }
    assert!(seen > 0, "the packs hold no symbol to round-trip");
}

#[test]
fn placing_a_symbol_is_one_undo_step_that_restores_the_semantic_hash() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    square(&mut s);
    for params in [json!({"slot":"terrain.mountain","x":5,"y":5,"rotation":30,"scale":2,"flip":true}), json!({"item":"town","pack":"dev-world","x":3,"y":4})] {
        let before = hash(&s);
        let id = place(&mut s, params);
        let after = hash(&s);
        assert_ne!(after, before);
        let (_, xform) = payload(&s, id);
        assert!(xform.x > 0 && xform.y > 0, "the instance is not at the point it was given");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "undo did not restore the map");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), after, "redo did not give the placed map back");
    }
}

/// D272: one call places a whole range, each peak with the settings above it or its own, in one undo step.
#[test]
fn a_symbol_is_placed_at_many_points_in_one_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    square(&mut s);
    let before = hash(&s);
    let more: Vec<_> = (0..20).map(|i| json!({"x": f64::from(i) - 9.0, "y": -5})).chain([json!({"x":0,"y":8,"scale":0.5,"flip":false})]).collect();
    let out = call(&r, &mut s, "symbol.place", json!({"slot":"terrain.mountain","x":-10,"y":-5,"scale":2,"flip":true,"seed":3,"more":more})).unwrap();
    assert_eq!(out.value["count"], 22);
    let ids: Vec<u64> = out.value["ids"]["objects"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
    assert!(ids.len() == 22 && out.value["ids"]["object"] == ids[0], "{}", out.value);
    assert!(ids.iter().all(|id| s.map().unwrap().object(ObjectId::from_raw(*id).unwrap()).is_some()));
    let placed: Vec<_> = s
        .map()
        .unwrap()
        .objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Instance { choice: SymbolChoice::Slot { variant_seed, .. }, xform, .. } => Some((*xform, *variant_seed)),
            _ => None,
        })
        .collect();
    assert_eq!(placed.len(), 22);
    let (last, rest) = placed.split_last().unwrap();
    assert!(rest.iter().all(|(x, _)| x.flip && x.scale == rest[0].0.scale) && rest.windows(2).all(|w| w[0].0.x < w[1].0.x), "{rest:?}");
    assert!(!last.0.flip && last.0.scale < rest[0].0.scale, "{last:?}");
    assert!(rest.windows(2).all(|w| w[0].1 != w[1].1), "their drawings differ");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    // One place that is not on the map refuses them all.
    let refused = call(&r, &mut s, "symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0,"more":[{"x":1e12,"y":0}]}));
    assert!(refused.is_err() && hash(&s) == before);
}

/// D272: a symbol named by item alone is taken from the map's look's own pack when it has one, not from another loaded
/// pack that happens to come first.
#[test]
fn an_item_without_a_pack_comes_from_the_maps_look() {
    use fantasymapcraft_tools::packs::{WORLD_PARCHMENT, WORLD_PENCIL, host_look, host_packs};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(fantasymapcraft_doc::MapKind::World).unwrap()).with_packs(host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    let from = |s: &mut Session| call(&r, s, "symbol.place", json!({"item":"hamlet.3","x":0,"y":0})).unwrap().value["placed"]["pack"].clone();
    assert_eq!(from(&mut s), WORLD_PARCHMENT);
    call(&r, &mut s, "look.apply", json!({"pack": WORLD_PENCIL, "look": "ink"})).unwrap();
    assert_eq!(from(&mut s), WORLD_PENCIL);
}

#[test]
fn each_transform_is_one_undo_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let a = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let b = place(&mut s, json!({"slot":"terrain.hill","x":20,"y":20}));
    for (name, params) in [
        ("object.transform", json!({"ids":[a,b],"move_by":[1.5,-2]})),
        ("object.transform", json!({"ids":[a],"move_to":[40,40]})),
        ("object.transform", json!({"ids":[a,b],"rotate_by":45})),
        ("object.transform", json!({"ids":[b],"rotate_to":-90})),
        ("object.transform", json!({"ids":[a,b],"scale_by":3})),
        ("object.transform", json!({"ids":[a],"scale_to":0.25})),
        ("object.transform", json!({"ids":[a,b],"flip":"toggle"})),
        ("symbol.swap", json!({"ids":[a,b],"seed":5})),
        ("symbol.swap", json!({"ids":[a],"item":"mountain-c"})),
    ] {
        let (before, drawn) = (hash(&s), preview(&mut s, AROUND));
        call(&r, &mut s, name, params.clone()).unwrap();
        let (after, now) = (hash(&s), preview(&mut s, AROUND));
        assert_ne!(after, before, "{params} changed nothing");
        // A new variant seed may pick the variant shown already; every other change shows.
        assert!(params.get("seed").is_some() || now != drawn, "{params} did not change the drawing");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "undoing {params} did not restore the map");
        assert!(preview(&mut s, AROUND) == drawn, "undoing {params} did not restore the drawing");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), after, "redoing {params} did not give its result back");
    }
}

#[test]
fn transforms_compose_and_their_inverses_restore_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let id = place(&mut s, json!({"slot":"terrain.mountain","x":50,"y":50,"rotation":10,"scale":1.5}));
    let t = |s: &mut Session, params: Value| {
        let mut params = params;
        params["ids"] = json!([id]);
        call(&r, s, "object.transform", params).unwrap();
    };
    // On the grid, nudges and turns add: moves in whole quanta (1/1024 map unit) and turns in whole
    // rotation steps (360/65536 degree) compose to their sum. Off-grid values are rounded first,
    // so only the rounded steps add.
    let start = payload(&s, id).1;
    let mut one = s.clone();
    let (q, step) = (1.0 / 1024.0, 360.0 / 65536.0);
    let moves = [(1280i64, -3072i64, 3187i64), (-4096, 513, 18433), (7, -1, 1)];
    for (dx, dy, turn) in moves {
        t(&mut one, json!({"move_by":[dx as f64 * q, dy as f64 * q],"rotate_by":turn as f64 * step}));
    }
    let moved = payload(&one, id).1;
    let (dx, dy, turn) = moves.iter().fold((0, 0, 0), |(x, y, r), &(dx, dy, dr)| (x + dx, y + dy, r + dr));
    assert_eq!((moved.x - start.x, moved.y - start.y), (dx, dy), "whole-quantum moves did not add");
    assert_eq!((i64::from(moved.rotation) - i64::from(start.rotation)).rem_euclid(65536), turn, "whole-step turns did not add");
    assert_eq!((moved.scale, moved.flip), (start.scale, start.flip));
    // Each change and its inverse give the map back, byte for byte by its semantic hash.
    let before = hash(&s);
    for (change, inverse) in [
        (json!({"move_by":[7.3,-2.1]}), json!({"move_by":[-7.3,2.1]})),
        (json!({"rotate_by":33.3}), json!({"rotate_by":-33.3})),
        (json!({"rotate_by":350}), json!({"rotate_by":-350})),
        (json!({"scale_by":2}), json!({"scale_by":0.5})),
        (json!({"scale_by":8,"rotate_by":-45,"move_by":[0.001,0]}), json!({"scale_by":0.125,"rotate_by":45,"move_by":[-0.001,0]})),
        (json!({"flip":"toggle"}), json!({"flip":"toggle"})),
    ] {
        t(&mut s, change.clone());
        assert_ne!(hash(&s), before, "{change} changed nothing");
        t(&mut s, inverse);
        assert_eq!(hash(&s), before, "{change} and its inverse did not restore the map");
    }
    // A typed value is where it says, whatever came before.
    t(&mut s, json!({"rotate_by":71,"scale_by":3}));
    t(&mut s, json!({"rotate_to":10,"scale_to":1.5}));
    assert_eq!(hash(&s), before);
}

/// `about` (R5 V5b2, the editor's transform box): a turn or a scale about a point carries every
/// anchor round it and turns or scales each symbol as well, in one undo step; a point past the
/// widest map, or `about` without a turn or scale by a factor, or beside a move or a typed value,
/// or with a locked label, is refused and changes nothing.
#[test]
fn a_turn_or_scale_about_a_point_carries_the_anchors_round_it_in_one_undo_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let a = place(&mut s, json!({"slot":"terrain.mountain","x":10,"y":20}));
    let b = place(&mut s, json!({"slot":"terrain.hill","x":30,"y":20}));
    let label = call(&r, &mut s, "label.add", json!({"text":"Vey","style":"names.default","anchor":{"point":[20,30]}})).unwrap().value["ids"]["object"]
        .as_u64()
        .unwrap();
    let centre = [20.0, 20.0];
    let gap = |s: &Session| {
        let (pa, pb) = (payload(s, a).1, payload(s, b).1);
        ((pa.x - pb.x) as f64, (pa.y - pb.y) as f64)
    };
    let mid = |s: &Session| {
        let (pa, pb) = (payload(s, a).1, payload(s, b).1);
        ((pa.x + pb.x) / 2, (pa.y + pb.y) / 2)
    };
    let (start, start_mid) = (gap(&s), mid(&s));
    for params in [json!({"ids":[a,b],"rotate_by":90,"about":centre}), json!({"ids":[a,b],"scale_by":2,"about":centre})] {
        let (before, steps) = (hash(&s), s.history().undo_steps().count());
        let (ra, rb) = (payload(&s, a).1, payload(&s, b).1);
        call(&r, &mut s, "object.transform", params.clone()).unwrap();
        let after = hash(&s);
        assert_eq!(s.history().undo_steps().count(), steps + 1, "{params} was not one undo step");
        let (na, nb) = (payload(&s, a).1, payload(&s, b).1);
        // The pair keeps its centre: the anchors were carried round the point, not each left put.
        assert_eq!(mid(&s), start_mid, "{params} moved the centre");
        let now = gap(&s);
        if params.get("rotate_by").is_some() {
            // A side-by-side pair now stands one above the other, the same distance apart.
            assert!(now.0.abs() < 1.0 && (now.1.abs() - start.0.abs()).abs() < 1.0, "{params}: {start:?} became {now:?}");
            assert!(na.rotation != ra.rotation && nb.rotation != rb.rotation, "{params} did not turn each symbol");
        } else {
            let far = |g: (f64, f64)| (g.0 * g.0 + g.1 * g.1).sqrt();
            assert!(far(now) > far(start) * 1.5, "{params} did not spread the anchors");
            assert!(na.scale > ra.scale && nb.scale > rb.scale, "{params} did not scale each symbol");
        }
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "undoing {params} did not restore the map");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), after, "redoing {params} did not give its result again");
    }
    // Names now participate too; the old mixed-batch refusal is still guarded for locks.
    let mixed_before = hash(&s);
    let symbol_scale = payload(&s, a).1.scale;
    call(&r, &mut s, "object.transform", json!({"ids":[a,label],"scale_by":2,"about":centre})).unwrap();
    assert!(payload(&s, a).1.scale > symbol_scale);
    let Payload::Label(name) = s.map().unwrap().object(ObjectId::from_raw(label).unwrap()).unwrap().payload() else { panic!() };
    assert!(name.overrides.size_scale.unwrap_or(1.0) > 1.0);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), mixed_before);
    call(&r, &mut s, "object.set_locked", json!({"ids":[label],"locked":true})).unwrap();
    let before = hash(&s);
    for params in [
        json!({"ids":[a,b],"rotate_by":15,"about":[1e300,0]}),
        json!({"ids":[a,b],"flip":"toggle","about":centre}),
        json!({"ids":[a,b],"rotate_by":15,"move_by":[1,0],"about":centre}),
        json!({"ids":[a,b],"rotate_to":15,"about":centre}),
        json!({"ids":[a,b],"scale_to":2,"about":centre}),
    ] {
        let refused = call(&r, &mut s, "object.transform", params.clone()).unwrap_err();
        assert!(matches!(refused.error, ToolError::BadParams { .. }), "{params} was not refused by its checks: {refused:?}");
    }
    for params in [json!({"ids":[a,label],"scale_by":2,"about":centre}), json!({"ids":[a,b],"scale_by":4,"about":[1e6,1e6]})] {
        call(&r, &mut s, "object.transform", params.clone()).unwrap_err();
        assert_eq!(hash(&s), before, "{params} changed the map");
    }
}

/// A turn `about` a point by other than a quarter turn rounds each carried anchor to the grid, so
/// turning back does not always restore it exactly (an anchor 2 quanta from the point, turned 45°
/// and back, can come back 1 quantum nearer): the loss is at most one quantum on each axis per
/// round trip, and the symbols' own turns do come back exactly.
#[test]
fn turning_about_a_point_and_back_moves_an_anchor_at_most_one_quantum() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let q = 1.0 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    let ids: Vec<u64> = [[2.0, 0.0], [3.0, 1.0], [5.0, -7.0], [1000.0, 333.0], [-40961.0, 12345.0]]
        .iter()
        .map(|[x, y]| place(&mut s, json!({"slot":"terrain.mountain","x":x * q,"y":y * q})))
        .collect();
    for degrees in [45.0, 30.0, 7.0, 123.0] {
        let before: Vec<Xform> = ids.iter().map(|&id| payload(&s, id).1).collect();
        call(&r, &mut s, "object.transform", json!({"ids":ids,"rotate_by":degrees,"about":[0,0]})).unwrap();
        call(&r, &mut s, "object.transform", json!({"ids":ids,"rotate_by":-degrees,"about":[0,0]})).unwrap();
        for (&id, was) in ids.iter().zip(&before) {
            let now = payload(&s, id).1;
            assert_eq!(now.rotation, was.rotation, "{degrees}° and back did not restore the turn");
            assert!((now.x - was.x).abs() <= 1 && (now.y - was.y).abs() <= 1, "{degrees}° and back moved {was:?} to {now:?}");
        }
    }
}

#[test]
fn a_swap_keeps_the_transform_and_the_id() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let id = place(&mut s, json!({"slot":"terrain.mountain","x":8,"y":9,"seed":1}));
    call(&r, &mut s, "object.transform", json!({"ids":[id],"rotate_by":30,"scale_by":2,"flip":"on"})).unwrap();
    let (choice, xform) = payload(&s, id);
    for params in [json!({"ids":[id],"seed":2}), json!({"ids":[id],"item":"mountain-b"}), json!({"ids":[id]}), json!({"ids":[id],"seed":3})] {
        let before = payload(&s, id).0;
        call(&r, &mut s, "symbol.swap", params.clone()).unwrap();
        let (now, kept) = payload(&s, id);
        assert_ne!(now, before, "{params} did not change the symbol");
        assert_eq!(kept, xform, "{params} changed the transform");
        assert_eq!(slot(&now), slot(&choice), "{params} changed the slot");
    }
    assert_ne!(payload(&s, id).0, choice);
    // Another slot's item does not fill this one, and nothing changes.
    let before = hash(&s);
    assert!(call(&r, &mut s, "symbol.swap", json!({"ids":[id],"item":"town"})).is_err());
    assert_eq!(hash(&s), before);
}

#[test]
fn a_locked_symbol_or_layer_refuses_every_symbol_command() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let added = |s: &mut Session, params: Value| call(&r, s, "layer.add", params).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let group = added(&mut s, json!({"core":"world.terrain","name":"Ranges","group":true}));
    let layer = added(&mut s, json!({"core":"world.terrain","name":"Peaks","parent":group}));
    let free = place(&mut s, json!({"slot":"terrain.hill","x":2,"y":2}));
    call(&r, &mut s, "symbol.place", json!({"slot":"terrain.hill","x":4,"y":4,"layer":layer})).unwrap();
    let list = call(&r, &mut s, "object.list", json!({"layer":layer})).unwrap();
    let locked = list.value["objects"][0]["id"].as_u64().unwrap();
    let object = ObjectId::from_raw(locked).unwrap();
    let node = |raw: u64| LayerTarget::Node(fantasymapcraft_doc::LayerId(ObjectId::from_raw(raw).unwrap()));
    for target in ["object", "layer", "group", "core"] {
        let map = s.map().unwrap();
        let map = match target {
            "object" => {
                let mut content = map.object(object).unwrap().content().clone();
                content.locked = true;
                map.with_object(object, content, &mut Bookkeeping::default()).unwrap()
            }
            "layer" => map.with_locked(node(layer), true).unwrap(),
            "group" => map.with_locked(node(group), true).unwrap(),
            _ => map.with_locked(LayerTarget::Core(CoreKind::WorldTerrain), true).unwrap(),
        };
        let mut commands = vec![
            ("object.transform", json!({"ids":[free,locked],"move_by":[1,1]})),
            ("object.transform", json!({"ids":[free,locked],"flip":"toggle"})),
            ("symbol.swap", json!({"ids":[free,locked],"seed":9})),
        ];
        if target != "object" {
            commands.push(("symbol.place", json!({"slot":"terrain.hill","x":6,"y":6,"layer":layer})));
        }
        for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Agent] {
            for (name, params) in &commands {
                let mut s = Session::with_map(map.clone(), None).unwrap().with_packs(packs());
                let before = hash(&s);
                let refused = r.invoke(&mut s, name, params.clone(), &Authority::without_files(caller), &CancelToken::new(), &NoProgress).unwrap_err();
                assert!(refused.message().english().contains("locked"), "{name} under a locked {target} was refused without naming the lock");
                assert_eq!(hash(&s), before);
            }
        }
    }
}

/// Which override a change should set.
type Flag = fn(&PlacementOverrides) -> bool;

#[test]
fn a_hand_change_to_a_fill_area_instance_is_kept_by_its_overrides() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let area = square(&mut s);
    let hand = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    // An instance a fill area placed (the map does not check the area it names).
    let map = s.map().unwrap();
    let mut content = map.object(ObjectId::from_raw(hand).unwrap()).unwrap().content().clone();
    if let Payload::Instance { area: a, .. } = &mut content.payload {
        *a = Some((ObjectId::from_raw(area).unwrap(), SlotKey { cell: [0, 0], ordinal: 0 }));
    }
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let (map, filled) = map.with_new_object(CoreKind::WorldTerrain, None, content, &mut bk).unwrap();
    let s = Session::with_map(map, None).unwrap().with_packs(packs());
    let filled = filled.raw();
    let overrides = |s: &Session, raw: u64| match s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
        Payload::Instance { placement, .. } => *placement,
        other => panic!("not an instance: {other:?}"),
    };
    let kept: [(&str, Value, Flag); 4] = [
        ("object.transform", json!({"move_by":[1,0]}), |p| p.moved),
        ("object.transform", json!({"rotate_by":90}), |p| p.scaled),
        ("object.transform", json!({"flip":"toggle"}), |p| p.pinned),
        ("symbol.swap", json!({"seed":4}), |p| p.variant),
    ];
    for (name, change, flag) in kept {
        for raw in [filled, hand] {
            let mut s = s.clone();
            let mut params = change.clone();
            params["ids"] = json!([raw]);
            assert!(!flag(&overrides(&s, raw)));
            call(&r, &mut s, name, params).unwrap();
            if raw == filled {
                assert!(flag(&overrides(&s, raw)), "{name} {change} on a fill area's instance is not kept through re-derivation");
            } else {
                assert_eq!(overrides(&s, raw), PlacementOverrides::default(), "a hand-placed instance gained overrides");
            }
        }
    }
}

#[test]
fn the_dev_world_pack_changes_only_with_its_version() {
    let pack = fantasymapcraft_tools::packs::dev_world_pack().unwrap();
    let digest: String = pack.content_hash().iter().map(|b| format!("{b:02x}")).collect();
    let version = pack.manifest().version;
    // Maps pin this pack by its exact content hash, so a version names one content only: a new
    // digest needs a new version, recorded below beside the old ones.
    for (i, (v, d)) in DEV_WORLD_RECORD.iter().enumerate() {
        assert!(
            DEV_WORLD_RECORD[..i].iter().all(|(w, e)| w != v || e == d),
            "version {v} of dev-world is recorded with two digests: bump `version` in crates/tools/packs/dev-world/pack.toml and record the new pair instead"
        );
    }
    assert!(DEV_WORLD_RECORD.windows(2).all(|w| w[0].0 < w[1].0), "DEV_WORLD_RECORD must list versions oldest first");
    assert_eq!(DEV_WORLD_RECORD.last().map(|r| r.0), Some(version), "dev-world's version is not the newest recorded one");
    assert!(
        DEV_WORLD_RECORD.contains(&(version, digest.as_str())),
        "dev-world {version} has the unrecorded digest {digest}: if its files changed, bump `version` in crates/tools/packs/dev-world/pack.toml, then add the new (version, digest) to DEV_WORLD_RECORD, keeping the old pairs"
    );
}

/// Every (version, content digest) dev-world has had, oldest first; never edit an entry.
const DEV_WORLD_RECORD: &[(u32, &str)] = &[
    (1, "f767d0de2521306e7b090d62f0272d11043be0ad445d727b7df624dab8b449bb"),
    (2, "a819c84db8652a34ca6887569c1519f13795385bc101aa3a33ead681eb829e44"),
    (3, "9cf385dcd38e6484c591ff6d602689e6b6f6b80d6cebc562381207c2378dc410"),
];

#[test]
fn hostile_values_are_refused_before_any_work() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let id = place(&mut s, json!({"slot":"terrain.mountain","x":5,"y":5}));
    let before = hash(&s);
    // Refused by the parameter checks, before `run`.
    for (name, params) in [
        ("symbol.place", json!({"slot":"terrain.mountain","x":1e308,"y":0})),
        ("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0,"scale":0})),
        ("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0,"scale":1e9})),
        ("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0,"scale":-1})),
        ("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0,"rotation":1e12})),
        ("symbol.place", json!({"slot":"Terrain Mountain","x":0,"y":0})),
        ("symbol.place", json!({"slot":"terrain.mountain","item":"town","x":0,"y":0})),
        ("symbol.place", json!({"x":0,"y":0})),
        ("object.transform", json!({"ids":[id],"scale_by":0})),
        ("object.transform", json!({"ids":[id],"scale_by":1e300})),
        ("object.transform", json!({"ids":[id],"scale_to":65})),
        ("object.transform", json!({"ids":[id],"move_by":[1e300,0]})),
        ("object.transform", json!({"ids":[id],"rotate_to":-1e9})),
        ("object.transform", json!({"ids":[id]})),
        ("object.transform", json!({"ids":[id],"move_by":[1,1],"move_to":[1,1]})),
        ("symbol.swap", json!({"ids":[]})),
        ("symbol.swap", json!({"ids":[id],"item":"town","seed":1})),
    ] {
        let refused = call(&r, &mut s, name, params.clone()).unwrap_err();
        assert!(matches!(refused.error, ToolError::BadParams { .. }), "{name} {params} was not refused by its checks: {refused:?}");
    }
    // Values JSON cannot carry are refused by the same checks.
    let nan = PlaceSymbol {
        slot: Some("terrain.mountain".into()),
        item: None,
        pack: None,
        x: f64::NAN,
        y: 0.0,
        rotation: None,
        scale: None,
        flip: None,
        face_street: false,
        seed: None,
        core: None,
        layer: None,
        colour: None,
        snap: None,
        more: Vec::new(),
    };
    assert!(nan.check().is_err());
    assert!(PlaceSymbol { x: 0.0, scale: Some(f64::NAN), ..nan.clone() }.check().is_err());
    assert!(PlaceSymbol { x: 0.0, rotation: Some(f64::INFINITY), ..nan.clone() }.check().is_err());
    let turn = Transform {
        ids: vec![id],
        offset: None,
        move_by: None,
        move_to: None,
        rotate_by: Some(f64::NAN),
        rotate_to: None,
        scale_by: None,
        scale_to: None,
        flip: None,
        about: None,
        line_widths: false,
    };
    assert!(turn.check().is_err());
    assert!(Transform { rotate_by: None, scale_by: Some(f64::NAN), ..turn.clone() }.check().is_err());
    assert!(Transform { rotate_by: Some(90.0), about: Some([f64::NAN, 0.0]), ..turn.clone() }.check().is_err());
    // Unknown symbols and points past the map's limits are refused by `run`, before staging.
    for (name, params) in [
        ("symbol.place", json!({"slot":"terrain.volcano","x":0,"y":0})),
        ("symbol.place", json!({"item":"dragon","x":0,"y":0})),
        ("symbol.place", json!({"item":"town","pack":"no-such-pack","x":0,"y":0})),
        ("symbol.place", json!({"slot":"terrain.mountain","x":1e7,"y":0})),
        ("object.transform", json!({"ids":[id],"move_by":[1e6,0]})),
        ("object.transform", json!({"ids":[id],"scale_by":4096})),
        ("symbol.swap", json!({"ids":[id],"item":"dragon"})),
    ] {
        call(&r, &mut s, name, params.clone()).unwrap_err();
        assert_eq!(hash(&s), before, "{name} {params} changed the map");
    }
}

/// The area the drawing tests look at, in map units: `[x0, y0, x1, y1]`.
const AROUND: [f64; 4] = [0.0, 0.0, 64.0, 64.0];

/// `render.preview` of `area` (map units), 512 pixels a side when square: its RGBA bytes.
fn preview(s: &mut Session, area: [f64; 4]) -> Vec<u8> {
    let r = fantasymapcraft_tools::registry().unwrap();
    let [x0, y0, x1, y1] = area;
    let out = call(&r, s, "render.preview", json!({"area":{"x0":x0,"y0":y0,"x1":x1,"y1":y1},"max_side":512})).unwrap();
    out.image.unwrap().rgba().to_vec()
}

/// The map rectangle (map units) of every pixel of `drawn` that differs from `under`, in a
/// 512-pixel square preview of `area`.
fn ink(drawn: &[u8], under: &[u8], area: [f64; 4]) -> Option<[f64; 4]> {
    let side = 512usize;
    let per = (area[2] - area[0]) / side as f64;
    let mut b: Option<[f64; 4]> = None;
    for (i, (p, q)) in drawn.chunks(4).zip(under.chunks(4)).enumerate() {
        if p != q {
            let (x, y) = ((i % side) as f64 * per + area[0], (i / side) as f64 * per + area[1]);
            b = Some(b.map_or([x, y, x + per, y + per], |[a, c, d, e]| [a.min(x), c.min(y), d.max(x + per), e.max(y + per)]));
        }
    }
    b
}

/// Whether `inner` lies inside `outer` grown by `by` on every side.
fn inside(inner: [f64; 4], outer: [f64; 4], by: f64) -> bool {
    inner[0] >= outer[0] - by && inner[1] >= outer[1] - by && inner[2] <= outer[2] + by && inner[3] <= outer[3] + by
}

#[test]
fn a_placed_symbol_draws_inside_its_footprint_at_its_place() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let area = [10.0, 10.0, 42.0, 42.0];
    let px = (area[2] - area[0]) / 512.0;
    let paper = preview(&mut s, area);
    // mountain-c leans: its peak is left of its anchor.
    let pack = fantasymapcraft_tools::packs::dev_world_pack().unwrap();
    let c = pack.symbol(&ItemId::new("mountain-c").unwrap()).unwrap();
    let k = c.info().default_size as f64 / c.size().x as f64 / 1024.0;
    let (ax, ay) = (c.anchor().x as f64 * k, c.anchor().y as f64 * k);
    let (w, h) = (c.size().x as f64 * k, c.size().y as f64 * k);
    // The box the symbol is drawn in, about its anchor at `(x, y)`: upright, or turned a quarter
    // clockwise (`y` down), at `scale`.
    let frame = |x: f64, y: f64, scale: f64, quarter: bool| {
        let [l, t, rt, b] = [-ax * scale, -ay * scale, (w - ax) * scale, (h - ay) * scale];
        if quarter { [x - b, y + l, x - t, y + rt] } else { [x + l, y + t, x + rt, y + b] }
    };
    let id = place(&mut s, json!({"item":"mountain-c","pack":"dev-world","x":20,"y":30}));
    let drawn = |s: &mut Session| ink(&preview(s, area), &paper, area).expect("the symbol is drawn");
    let at = drawn(&mut s);
    assert!(inside(at, frame(20.0, 30.0, 1.0, false), px), "{at:?} is not inside its box");
    assert!(inside([20.0, 30.0, 20.0, 30.0], at, px), "its anchor point is not under its ink");
    assert!(at[2] - at[0] > 0.8 * w, "only part of it is drawn: {at:?}");
    // The topmost ink, left of the anchor; mirrored, right of it.
    let top = |s: &mut Session| {
        let img = preview(s, area);
        let row = (0..512).find(|&y| (0..512).any(|x| img[(y * 512 + x) * 4..][..4] != paper[(y * 512 + x) * 4..][..4])).unwrap();
        let xs: Vec<usize> = (0..512).filter(|&x| img[(row * 512 + x) * 4..][..4] != paper[(row * 512 + x) * 4..][..4]).collect();
        area[0] + (xs[0] + xs[xs.len() - 1]) as f64 / 2.0 * px
    };
    assert!(top(&mut s) < 20.0);
    // Moved: the same drawing, moved by as much.
    call(&r, &mut s, "object.transform", json!({"ids":[id],"move_by":[5,-3]})).unwrap();
    let moved = drawn(&mut s);
    for i in 0..4 {
        let by = if i % 2 == 0 { 5.0 } else { -3.0 };
        assert!((moved[i] - at[i] - by).abs() <= px, "edge {i} moved from {} to {}", at[i], moved[i]);
    }
    // Turned a quarter: inside the turned box, and out of the upright one.
    call(&r, &mut s, "object.transform", json!({"ids":[id],"rotate_to":90})).unwrap();
    let turned = drawn(&mut s);
    assert!(inside(turned, frame(25.0, 27.0, 1.0, true), px), "{turned:?} is not inside its turned box");
    assert!(!inside(turned, frame(25.0, 27.0, 1.0, false), px), "{turned:?} did not turn");
    // Twice as large: inside the doubled box, and wider than before.
    call(&r, &mut s, "object.transform", json!({"ids":[id],"rotate_to":0,"scale_to":2})).unwrap();
    let doubled = drawn(&mut s);
    assert!(inside(doubled, frame(25.0, 27.0, 2.0, false), px), "{doubled:?} is not inside its doubled box");
    assert!(doubled[2] - doubled[0] > 1.8 * (moved[2] - moved[0]));
    // Mirrored: the peak leans the other way.
    call(&r, &mut s, "object.transform", json!({"ids":[id],"scale_to":1,"flip":"on"})).unwrap();
    assert!(inside(drawn(&mut s), frame(25.0, 27.0, 1.0, false), px));
    assert!(top(&mut s) > 25.0, "the mirrored peak is not right of the anchor");
}

#[test]
fn a_swap_changes_the_drawing_and_keeps_its_place() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let paper = preview(&mut s, AROUND);
    let id = place(&mut s, json!({"item":"mountain-a","x":30,"y":30,"rotation":30}));
    let before = preview(&mut s, AROUND);
    let at = ink(&before, &paper, AROUND).unwrap();
    call(&r, &mut s, "symbol.swap", json!({"ids":[id],"item":"mountain-b"})).unwrap();
    let after = preview(&mut s, AROUND);
    assert!(after != before, "the swap did not change the drawing");
    let now = ink(&after, &paper, AROUND).unwrap();
    // The same box, turned the same way: its anchor and extent stay within a symbol of the old.
    assert!(inside([30.0, 30.0, 30.0, 30.0], now, 0.2), "{now:?} left its place");
    assert!(inside(now, at, 1.5), "{now:?} is not where {at:?} was");
}

#[test]
fn a_symbol_that_is_not_loaded_draws_a_placeholder_and_says_so() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let paper = preview(&mut s, AROUND);
    place(&mut s, json!({"item":"town","x":20,"y":20}));
    // The same map in a session without dev-world: the pinned town is missing.
    let map = s.map().unwrap().clone();
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut bare = Session::with_map(map, Some(look)).unwrap().with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()]);
    let [x0, y0, x1, y1] = AROUND;
    let out = call(&r, &mut bare, "render.preview", json!({"area":{"x0":x0,"y0":y0,"x1":x1,"y1":y1},"max_side":512})).unwrap();
    let words: Vec<String> = out.notices.iter().map(|m| m.english()).collect();
    assert!(words.iter().filter(|w| w.contains("dev-world") && w.contains("(town)") && w.contains("marked placeholder")).count() == 1, "{words:?}");
    let drawn = ink(out.image.unwrap().rgba(), &paper, AROUND).expect("the placeholder is drawn");
    assert!(inside([20.0, 20.0, 20.0, 20.0], drawn, 0.0), "the placeholder is not at the symbol's place: {drawn:?}");
    // With the pack loaded, nothing is said.
    let out = call(&r, &mut s, "render.preview", json!({"area":{"x0":x0,"y0":y0,"x1":x1,"y1":y1},"max_side":512})).unwrap();
    assert!(!out.notices.iter().any(|n| n.english().contains("dev-world")));
}

fn packs() -> Vec<Pack> {
    vec![fantasymapcraft_engine::looks::development_pack().unwrap(), fantasymapcraft_tools::packs::dev_world_pack().unwrap()]
}

/// The slot an instance's choice shows: stored, or the pinned dev-world symbol's.
fn slot(choice: &SymbolChoice) -> String {
    match choice {
        SymbolChoice::Slot { slot, .. } => slot.as_str().to_owned(),
        SymbolChoice::Pinned { symbol, .. } => {
            let pack = fantasymapcraft_tools::packs::dev_world_pack().unwrap();
            pack.symbol(&ItemId::new(symbol.as_str()).unwrap()).unwrap().slot().as_str().to_owned()
        }
    }
}

/// D166 J2: World Parchment is the hosts' World pack and Colour look, loaded once per process
/// ahead of `dev-world` so its art wins shared slots while pinned `dev-world` symbols stay
/// resolvable; Market Town is the City pack and look, its styles its palette's colours; Battle maps keep
/// the development look.
#[test]
fn host_packs_and_looks_are_parchment_market_town_and_stone_and_timber() {
    use fantasymapcraft_derive::{Budget, Lod, Notice, Partition, View, ViewId, Work, build_display_list};
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_engine::looks;
    use fantasymapcraft_geom::{GridPoint, GridRect};
    use fantasymapcraft_pack::{Paint as PackPaint, Role, StyleKey};
    use fantasymapcraft_tools::packs::{
        BATTLE_STONE_AND_TIMBER, CITY_MARKET_TOWN, DEV_WORLD, PARCHMENT_LOOK, WORLD_PARCHMENT, battle_stone_and_timber_pack, city_market_town_pack,
        development_packs, host_look, host_packs, world_parchment_pack,
    };

    let first = host_packs().unwrap();
    let second = host_packs().unwrap();
    assert_eq!(first[0].manifest().id.as_str(), WORLD_PARCHMENT);
    assert_eq!(first[1].manifest().id.as_str(), CITY_MARKET_TOWN);
    assert_eq!(first[2].manifest().id.as_str(), BATTLE_STONE_AND_TIMBER);
    assert_eq!(first[3].manifest().id.as_str(), looks::DEVELOPMENT_PACK);
    assert_eq!(first[4].manifest().id.as_str(), DEV_WORLD);
    assert_eq!(first[0].key(), second[0].key(), "world-parchment loads deterministically once per process");

    let parchment = world_parchment_pack().unwrap();
    for symbol in parchment.symbols() {
        assert_eq!(&slot_of(&slot_ref(symbol.slot()).unwrap()).unwrap(), symbol.slot());
        assert_eq!(&ItemId::new(item_ref(symbol.id()).unwrap().as_str()).unwrap(), symbol.id());
    }

    let world_look = host_look(MapKind::World).unwrap();
    let dev_world_look = looks::development(MapKind::World).unwrap();
    let palette = parchment.look_palette(&world_look).expect("Parchment's Colour look names its palette");
    let colour = |role: Role| match palette.paint(role).unwrap() {
        PackPaint::Colour(c) => *c,
        PackPaint::Pattern(p) => panic!("expected solid colour for {role:?}, got pattern {p}"),
    };
    fn style_of<'a>(l: &'a fantasymapcraft_pack::Look, key: &str) -> &'a fantasymapcraft_pack::Style {
        l.styles.get(&StyleKey::new(key).unwrap()).unwrap()
    }
    assert_eq!(world_look.id.as_str(), PARCHMENT_LOOK);
    assert_eq!(style_of(&world_look, "world.land").fill, Some(colour(Role::Ground)));
    assert_eq!(style_of(&world_look, "world.land").ink, Some(colour(Role::Ink)));
    assert_eq!(style_of(&world_look, "world.paper").fill, Some(colour(Role::Paper)));
    assert_eq!(style_of(&world_look, "world.water").fill, Some(colour(Role::Sea)));
    assert_eq!(style_of(&world_look, "world.water").ink, Some(colour(Role::WaterInk)));
    assert_ne!(world_look, dev_world_look);
    assert_ne!(style_of(&world_look, "world.paper").fill, style_of(&dev_world_look, "world.paper").fill);
    assert_ne!(style_of(&world_look, "world.water").fill, style_of(&dev_world_look, "world.water").fill);
    assert_ne!(style_of(&world_look, "world.land").ink, style_of(&dev_world_look, "world.land").ink);
    let (town, town_look) = (city_market_town_pack().unwrap(), host_look(MapKind::City).unwrap());
    let town_palette = town.look_palette(&town_look).expect("Market Town's look names its palette");
    for (key, role) in [("city.paper", Role::Ground), ("city.streets", Role::Street), ("city.water", Role::Water)] {
        assert_eq!(style_of(&town_look, key).fill.map(PackPaint::Colour).as_ref(), town_palette.paint(role), "{key}");
    }
    // A Battle map that names no look (every one made before R7 B0) keeps the development look; a new one is given
    // Stone and Timber's.
    assert_eq!(host_look(MapKind::Battle).unwrap(), looks::development(MapKind::Battle).unwrap());
    let (battle, battle_look) = (battle_stone_and_timber_pack().unwrap(), fantasymapcraft_tools::packs::new_map_look(MapKind::Battle).unwrap());
    let battle_palette = battle.look_palette(&battle_look).expect("Stone and Timber's look names its palette");
    for (key, role) in [("battle.floors", Role::Floor), ("battle.walls", Role::Wall)] {
        assert_eq!(style_of(&battle_look, key).fill.map(PackPaint::Colour).as_ref(), battle_palette.paint(role), "{key}");
    }

    // `terrain.mountain` placed by slot draws Parchment's mountain, not dev-world's.
    let r = fantasymapcraft_tools::registry().unwrap();
    let draw_mountain = |packs: Vec<std::sync::Arc<Pack>>| {
        let mut s = Session::new().with_look(world_look.clone()).with_packs(packs);
        call(&r, &mut s, "map.new", json!({"kind":"world","seed":7})).unwrap();
        call(&r, &mut s, "symbol.place", json!({"slot":"terrain.mountain","x":25,"y":25,"seed":1})).unwrap();
        let out = call(&r, &mut s, "render.preview", json!({"area":{"x0":0,"y0":0,"x1":50,"y1":50},"max_side":256})).unwrap();
        assert!(!out.notices.iter().any(|n| n.english().contains("placeholder")), "{:?}", out.notices);
        out.image.unwrap().rgba().to_vec()
    };
    let with_host = draw_mountain(host_packs().unwrap().into());
    let with_parchment_only = draw_mountain([world_parchment_pack().unwrap(), looks::development_pack().unwrap()].map(std::sync::Arc::new).into());
    let with_dev_only = draw_mountain(development_packs().unwrap().map(std::sync::Arc::new).into());
    assert_eq!(with_host, with_parchment_only, "host_packs resolves terrain.mountain to World Parchment");
    assert_ne!(with_host, with_dev_only, "World Parchment's mountain differs from dev-world's");

    // A `landmark.castle` item places (both by item and by slot), dev-world pinned items still
    // resolve, and realms and roads draw with Parchment's colours and no missing-colour notice.
    let mut s = Session::new().with_look(world_look.clone()).with_packs(host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world","seed":7})).unwrap();
    let mut s = crate::look::from_development(s);
    fill(&mut s, json!([[[-60, -60], [60, -60], [60, 60], [-60, 60]]]));
    call(&r, &mut s, "symbol.place", json!({"item":"castle.2","pack":WORLD_PARCHMENT,"x":10,"y":10})).unwrap();
    call(&r, &mut s, "symbol.place", json!({"slot":"landmark.castle","x":-15,"y":10,"seed":2})).unwrap();
    call(&r, &mut s, "symbol.place", json!({"item":"town","pack":DEV_WORLD,"x":-15,"y":-15})).unwrap();
    call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[-40, 0], [40, 0]]})).unwrap();
    call(&r, &mut s, "realm.draw", json!({"name":"Valoria","rings":[[[-40, -40], [40, -40], [40, 40], [-40, 40]]],"colour":"realm_1"})).unwrap();

    let (Some(map), _) = s.view() else { panic!("no map") };
    let area = GridRect::new(GridPoint::new(-80 * 1024, -80 * 1024), GridPoint::new(80 * 1024, 80 * 1024));
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_display_list(
        View { id: ViewId(1), map, packs: s.packs(), fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &world_look,
        Lod::FULL,
        area,
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::RealmColour { .. })), "realms take palette colours: {:?}", built.notices);
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::MissingRole { .. })), "no missing colour for Places or any World layer: {:?}", built.notices);
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::Placeholder { .. } | Notice::PackNotHere { .. })), "every symbol resolved: {:?}", built.notices);
}

// ---- object.restyle (R5 SC5) -------------------------------------------------------------------

/// A world map whose session loaded the hosts' packs (World Parchment first) under the development
/// look, so the same map can also be drawn under Parchment's Colour look.
fn host_session() -> Session {
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(packs);
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"world","seed":5})).unwrap();
    s
}

/// What each placed symbol is drawn as under `look`, by object: its symbol, transform and paints.
pub(super) fn drawn(
    s: &Session,
    look: &fantasymapcraft_pack::Look,
) -> std::collections::BTreeMap<u64, (fantasymapcraft_derive::SymbolDef, [f64; 6], fantasymapcraft_derive::RolePaints)> {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, View, Work, build_display_list};
    let (map, view) = s.view();
    let map = map.unwrap();
    let cancel = CancelToken::new();
    let built = build_display_list(
        View { id: view, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
        look,
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap();
    let mut out = std::collections::BTreeMap::new();
    let mut stack: Vec<(Option<ObjectId>, &Item)> = built.list.items().iter().map(|i| (None, i)).collect();
    while let Some((owner, item)) = stack.pop() {
        match item {
            Item::Group { object, items, .. } => stack.extend(items.iter().map(|i| (object.or(owner), i))),
            Item::Instance { symbol, xform, paints } => {
                let def = built.list.defs().symbol(*symbol).unwrap().clone();
                out.insert(owner.unwrap().raw(), (def, xform.get(), (**paints).clone()));
            }
            _ => {}
        }
    }
    out
}

/// The colour roles `id`'s symbol paints under the session's look.
pub(super) fn roles(s: &Session, id: u64) -> Vec<fantasymapcraft_derive::SymbolRole> {
    use fantasymapcraft_derive::{Budget, Work};
    let o = s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap();
    let Payload::Instance { choice, .. } = o.payload() else { panic!("not a symbol") };
    let cancel = CancelToken::new();
    fantasymapcraft_derive::symbol_roles(
        s.packs(),
        s.look().unwrap(),
        s.map(),
        choice,
        &o.content().style,
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap()
    .unwrap()
}

/// E3.1's recolour (R5 SC5): an instance's own colour for one role changes only that role's paint
/// of only that instance; its other roles, its geometry and every other symbol stay as drawn, and
/// undo gives the look's colour back.
#[test]
fn a_recoloured_instance_changes_only_its_role_paints() {
    use fantasymapcraft_derive::Paint;
    use fantasymapcraft_pack::Colour;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = host_session();
    let a = place(&mut s, json!({"slot":"landmark.castle","x":10,"y":10,"seed":2}));
    let b = place(&mut s, json!({"slot":"landmark.castle","x":40,"y":10,"seed":2}));
    let painted: Vec<_> = roles(&s, a).into_iter().filter(|r| r.look.is_some()).collect();
    assert!(painted.len() >= 2, "the castle paints one role only, so nothing shows that the others stay: {painted:?}");
    let role = painted[0].role;
    let red = Colour([200, 20, 30, 255]);
    assert_ne!(painted[0].look, Some(Paint::Solid(red)));
    let look = s.look().unwrap().clone();
    let (before, hash_before) = (drawn(&s, &look), hash(&s));
    call(&r, &mut s, "object.restyle", json!({"ids":[a],"role":role.as_str(),"colour":"#c8141e"})).unwrap();
    let after = drawn(&s, &look);
    assert_eq!(after[&a].2.paint(role), Some(Paint::Solid(red)), "the role is not painted in the instance's own colour");
    for other in painted.iter().skip(1) {
        assert_eq!(after[&a].2.paint(other.role), before[&a].2.paint(other.role), "{:?} changed with {role:?}", other.role);
    }
    assert_eq!((&after[&a].0, after[&a].1, after[&a].2.line_width()), (&before[&a].0, before[&a].1, before[&a].2.line_width()), "the geometry changed");
    assert_eq!(after[&b], before[&b], "the other castle changed");
    assert_eq!(roles(&s, a).iter().find(|x| x.role == role).unwrap().own, Some(red));
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), hash_before);
    assert_eq!(drawn(&s, &look), before, "undo did not give the look's colour back");
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    // Resetting the role, or every role, gives the look's colour back, each one undo step.
    for reset in [json!({"ids":[a],"role":role.as_str(),"reset":true}), json!({"ids":[a],"reset":true})] {
        call(&r, &mut s, "object.restyle", reset.clone()).unwrap();
        assert_eq!(hash(&s), hash_before, "{reset} did not give the look's colours back");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(drawn(&s, &look), after);
    }
}

/// An own colour is the object's, not the look's: drawn under another look (World Parchment's
/// palette instead of its pack's own) the role keeps it, while the look changes the rest.
#[test]
fn a_look_switch_keeps_an_instances_own_colour() {
    use fantasymapcraft_derive::Paint;
    use fantasymapcraft_pack::Colour;
    let r = fantasymapcraft_tools::registry().unwrap();
    let s = host_session();
    let mut s = super::naming_no_look(&s, fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap());
    // A development symbol: its own pack's palette paints it under the development look, World
    // Parchment's palette under Parchment's.
    let a = place(&mut s, json!({"item":"town","pack":"dev-world","x":10,"y":10}));
    let roles = roles(&s, a);
    let role = roles.iter().find(|r| r.look.is_some()).unwrap().role;
    call(&r, &mut s, "object.restyle", json!({"ids":[a],"role":role.as_str(),"colour":"#1040a0"})).unwrap();
    let development = s.look().unwrap().clone();
    let parchment = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let (dev, parch) = (drawn(&s, &development), drawn(&s, &parchment));
    let blue = Some(Paint::Solid(Colour([0x10, 0x40, 0xa0, 255])));
    assert_eq!((dev[&a].2.paint(role), parch[&a].2.paint(role)), (blue, blue), "a look switch lost the own colour");
    assert!(
        roles.iter().any(|x| x.role != role && dev[&a].2.paint(x.role) != parch[&a].2.paint(x.role)),
        "the looks paint the town alike, so the switch shows nothing"
    );
}

/// A recolour is journalled: the map recovered from the recovery folder draws the own colour.
#[test]
fn a_recolour_survives_reopening_from_the_recovery_folder() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = host_session();
    let a = place(&mut s, json!({"slot":"landmark.castle","x":10,"y":10,"seed":2}));
    let role = roles(&s, a)[0].role;
    let fs = fantasymapcraft_testkit::memfs::MemFs::new();
    s.attach(super::durability::owned(&fs), super::durability::options()).unwrap();
    call(&r, &mut s, "object.restyle", json!({"ids":[a],"role":role.as_str(),"colour":"#203040"})).unwrap();
    let (restyled, look) = (hash(&s), s.look().unwrap().clone());
    let drawn_before = drawn(&s, &look);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(super::durability::owned(&fs), Some(look.clone()), super::durability::options()).unwrap();
    let recovered = recovered.with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    assert_eq!(hash(&recovered), restyled);
    assert_eq!(drawn(&recovered, &look), drawn_before);
}

/// A role the symbol does not paint, an object that is not a placed symbol and a locked symbol are
/// refused by name, and nothing changes.
#[test]
fn restyling_an_unknown_role_a_non_symbol_or_a_locked_symbol_is_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = host_session();
    let land = fill(&mut s, json!([[[0, 0], [60, 0], [60, 60], [0, 60]]]));
    let a = place(&mut s, json!({"slot":"landmark.castle","x":10,"y":10,"seed":2}));
    let b = place(&mut s, json!({"slot":"landmark.castle","x":40,"y":10,"seed":2}));
    let unpainted = fantasymapcraft_pack::Mode::World.roles().iter().find(|role| !roles(&s, a).iter().any(|x| x.role == **role)).unwrap();
    call(&r, &mut s, "object.set_locked", json!({"ids":[b],"locked":true})).unwrap();
    let before = hash(&s);
    let role = roles(&s, a)[0].role.as_str();
    for (params, says) in [
        (json!({"ids":[a],"role":unpainted.as_str(),"colour":"#ff0000"}), "has no"),
        (json!({"ids":[a],"role":"no_such_role","colour":"#ff0000"}), "colour role"),
        (json!({"ids":[a, land],"role":role,"colour":"#ff0000"}), "not a placed symbol"),
        (json!({"ids":[a, b],"role":role,"colour":"#ff0000"}), "locked"),
        (json!({"ids":[a],"role":role,"colour":"red"}), "#rrggbb"),
        (json!({"ids":[a],"colour":"#ff0000"}), "role"),
    ] {
        let refused = call(&r, &mut s, "object.restyle", params.clone()).unwrap_err();
        assert!(refused.message().english().contains(says), "{params}: {}", refused.message().english());
        assert_eq!(hash(&s), before, "{params} changed the map");
    }
}

/// A fill's symbol recoloured by hand is kept, with its colour and its name, when the fill is
/// spaced again (a map scale change) as one swapped by hand is, while plain neighbours that no longer
/// fit are dropped; undo restores both.
#[test]
fn a_recoloured_fill_symbol_survives_a_respacing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    call(&r, &mut s, "map.set_content_scale", json!({"scale":12})).unwrap();
    let made = call(
        &r,
        &mut s,
        "scatter.fill",
        json!({"polygon":[[[-400,-400],[400,-400],[400,400],[-400,400]]],"mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":425,"adapts":false}),
    )
    .unwrap();
    let fill = made.value["fill"].as_u64().unwrap();
    let members: Vec<u64> = super::scatter::instances(&s, fill).keys().copied().collect();
    // Which members a coarser spacing drops, worked out on a copy: recolour one of them.
    let mut probe = s.clone();
    call(&r, &mut probe, "map.set_content_scale", json!({"scale":24})).unwrap();
    let kept = super::scatter::instances(&probe, fill);
    let dropped: Vec<u64> = members.iter().copied().filter(|id| !kept.contains_key(id)).collect();
    assert!(dropped.len() >= 2, "the coarser spacing drops too few symbols to show anything");
    let (chosen, plain) = (dropped[0], dropped[1]);
    // And one the coarser spacing keeps but moves: re-derivation rewrites it, its name included.
    let original = super::scatter::instances(&s, fill);
    let moved = *kept.iter().find(|(id, k)| original.get(id).is_some_and(|o| o.1 != k.1)).expect("no kept symbol moves").0;
    let role = roles(&s, chosen)[0].role;
    for (id, name) in [(chosen, "Old Blue"), (moved, "Old Green")] {
        call(&r, &mut s, "object.rename", json!({"id":id,"name":name})).unwrap();
        call(&r, &mut s, "object.restyle", json!({"ids":[id],"role":role.as_str(),"colour":"#305020"})).unwrap();
    }
    let before = hash(&s);
    call(&r, &mut s, "map.set_content_scale", json!({"scale":24})).unwrap();
    let map = s.map().unwrap();
    let o = map.object(ObjectId::from_raw(chosen).unwrap()).expect("the recoloured symbol was removed");
    assert!(!o.content().style.is_empty(), "the recoloured symbol lost its own colour");
    assert_eq!(o.name(), "Old Blue");
    let m = map.object(ObjectId::from_raw(moved).unwrap()).expect("the moved recoloured symbol was removed");
    assert_eq!((m.name(), m.content().style.is_empty()), ("Old Green", false), "a rewritten recoloured symbol lost its name or colour");
    assert!(map.object(ObjectId::from_raw(plain).unwrap()).is_none(), "a plain neighbour that no longer fits was kept");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

#[test]
fn reset_all_needs_no_loaded_symbol() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = crate::look::from_development(host_session());
    let id = place(&mut s, json!({"item":"town","pack":"dev-world","x":10,"y":10}));
    let clean = hash(&s);
    let role = roles(&s, id).into_iter().find(|r| r.look.is_some()).unwrap().role;
    call(&r, &mut s, "object.restyle", json!({"ids":[id],"role":role.as_str(),"colour":"#c8141e"})).unwrap();
    let coloured = hash(&s);
    assert_ne!(coloured, clean);
    let mut bare = Session::with_map(s.map().unwrap().clone(), s.look().cloned()).unwrap();
    assert!(bare.packs().is_empty());
    call(&r, &mut bare, "object.restyle", json!({"ids":[id],"reset":true})).unwrap();
    assert_eq!(hash(&bare), clean);
    call(&r, &mut bare, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&bare), coloured);
}
