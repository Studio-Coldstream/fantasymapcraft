//! The hostile-input sweep of reading a map: whatever bytes arrive, reading never panics or hangs,
//! and what is accepted is a valid map that writes back to the same content.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, FillSource, LoadedMap, MapKind, ObjectContent, PaperSheet, Payload, RollEdges, RollSurface, SourceRef, SourceRole,
};

use crate::{every_kind, fill_area, land, new_map, paper, tipped_land, tips, world};

fn sweep(label: &str, seed: Vec<u8>) {
    hammer(&HammerConfig::new(label, 2000), &seed, |bytes| {
        if let Ok(loaded) = serde_json::from_slice::<LoadedMap>(bytes) {
            let map = loaded.into_map(&mut Bookkeeping::default()).unwrap();
            assert!(map.validate().is_ok() && map.check_network().is_ok(), "accepted but invalid");
            let again: LoadedMap = serde_json::from_slice(&serde_json::to_vec(&map).unwrap()).unwrap();
            assert_eq!(again.into_map(&mut Bookkeeping::default()).unwrap().semantic_hash(), map.semantic_hash(), "accepted but does not round-trip");
        }
    });
}

#[test]
fn maps_from_hostile_bytes_are_refused_or_valid() {
    let mut bk = Bookkeeping::default();
    sweep("doc world map", serde_json::to_vec(&world(&mut bk)).unwrap());

    let map = world(&mut bk).with_reference(Some(crate::reference(&[7; 64]))).unwrap();
    sweep("doc world map with a reference picture", serde_json::to_vec(&map).unwrap());

    // Groups, a rolled sheet and a Battle map's grid.
    let map = world(&mut bk);
    let (map, group) = map.with_new_node(CoreKind::WorldWater, None, "Seas", true, &mut bk).unwrap();
    let (map, layer) = map.with_new_node(CoreKind::WorldWater, Some(group), "Bays", false, &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldWater, Some(layer), land(&mut bk, 0, 256), &mut bk).unwrap();
    let surface = RollSurface {
        turns: 0.8,
        looseness: 0.3,
        taper: -0.2,
        skew: 0.1,
        waviness: 0.4,
        edges: RollEdges { left: true, right: true, ..RollEdges::default() },
        corner_curl: 0.5,
        end_flare: [0.2, 0.6],
        seed: fantasymapcraft_base::Seed(3),
        whole_map: false,
    };
    let map = map.with_paper(Some(PaperSheet { surface: Some(surface), ..paper(&mut bk) })).unwrap();
    sweep("doc world map with groups and roll", serde_json::to_vec(&map).unwrap());

    // R5's kinds: fill areas, placed symbols (by slot and pinned, of an area and by hand, a
    // tombstone), a generation record, a renamed, half-opaque layer. The map itself round-trips.
    let (map, _, _) = every_kind(&mut bk);
    let bytes = serde_json::to_vec(&map).unwrap();
    let again = serde_json::from_slice::<LoadedMap>(&bytes).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    assert_eq!(again.semantic_hash(), map.semantic_hash(), "every kind round-trips");
    sweep("doc world map with symbols, fill areas and records", bytes);

    // A fill area with sources of every kind and role (R5 SC4).
    let (map, area, tree) = every_kind(&mut bk);
    let mut sourced = fill_area(0, 4096);
    let source = |role, of| FillSource { role, of };
    sourced.sources = vec![
        source(SourceRole::Area, SourceRef::Object(area)),
        source(SourceRole::Bound, SourceRef::Core(CoreKind::WorldLand)),
        source(SourceRole::Avoid, SourceRef::Object(tree)),
        source(SourceRole::Avoid, SourceRef::Layer(map.layer(CoreKind::WorldWater).unwrap().insert_into)),
    ];
    let (map, _) = map.with_new_object(CoreKind::WorldTerrain, None, ObjectContent::new("Glade", Payload::FillArea(sourced)), &mut bk).unwrap();
    sweep("doc world map with a fill area's sources", serde_json::to_vec(&map).unwrap());

    // R5 LI5a: a road network; an accepted map also holds the network invariant.
    let (map, _, _, _) = crate::crossroads(&mut bk);
    sweep("doc world map with a road junction", serde_json::to_vec(&map).unwrap());

    // R4 K1: a partial look with map overrides, and a symbol's style overrides.
    let (map, _) = crate::looks::looked(&mut bk);
    sweep("doc world map with a partial look and a styled symbol", serde_json::to_vec(&map).unwrap());

    // R5 CO2a: shore tips on a fill and on a settled run.
    let map = world(&mut bk);
    let (map, _) = map
        .with_new_object(CoreKind::WorldLand, None, tipped_land(&mut bk, 0, 4096, Some(tips(0.5, &[(0, "land-beach"), (2, "land-rocky")])), false), &mut bk)
        .unwrap();
    let (map, _) = map
        .with_new_object(CoreKind::WorldLand, None, tipped_land(&mut bk, 8192, 4096, Some(tips(1.0, &[(0, "land-rocky"), (1, "land-beach")])), true), &mut bk)
        .unwrap();
    sweep("doc world map with shore tips", serde_json::to_vec(&map).unwrap());

    let mut battle = serde_json::to_value(new_map(MapKind::Battle, &mut bk)).unwrap();
    battle["meta"]["grid"] = serde_json::json!({ "log2": 10 });
    sweep("doc battle map", serde_json::to_vec(&battle).unwrap());

    // R7 §3: a grid in feet, and a wall plan (two rooms sharing a wall, a door, a freestanding wall).
    let units = Some(fantasymapcraft_doc::GridUnits { amount: 5.0, unit: fantasymapcraft_doc::LengthUnit::Feet });
    let planned = crate::wall_plans::battle(&mut bk, units, Some(crate::wall_plans::two_rooms()));
    sweep("doc battle map with a wall plan", serde_json::to_vec(&planned).unwrap());
    // Review of #883: the plan's next ids at the largest it may hold, and a second plan beside it (refused).
    let mut top = crate::wall_plans::two_rooms();
    let max = fantasymapcraft_doc::wall_plan::MAX_PLAN_ID;
    (top.next_wall, top.next_room, top.next_opening) = (max, max, max);
    let topped = crate::wall_plans::battle(&mut bk, units, Some(top));
    sweep("doc battle map with a wall plan at its largest ids", serde_json::to_vec(&topped).unwrap());
    let mut doubled = serde_json::to_value(&planned).unwrap();
    let objects = doubled["objects"].as_array_mut().unwrap();
    let mut copy = objects[0].clone();
    copy["id"] = serde_json::json!(copy["id"].as_u64().unwrap() + 1000);
    objects.push(copy);
    sweep("doc battle map with two wall plans", serde_json::to_vec(&doubled).unwrap());
}

#[test]
fn legacy_names_with_controls_load_unchanged() {
    let mut bk = Bookkeeping::default();
    let name = "a\nb\u{7}\u{202e}\u{2028}\u{2029}";
    let (map, _) = world(&mut bk).with_new_node(CoreKind::WorldWater, None, name, true, &mut bk).unwrap();
    let mut content = land(&mut bk, 0, 256);
    content.name = name.into();
    let (map, _) = map.with_new_object(CoreKind::WorldWater, None, content, &mut bk).unwrap();
    let map = map.with_title(name).unwrap();
    let bytes = serde_json::to_vec(&map).unwrap();
    let loaded = serde_json::from_slice::<LoadedMap>(&bytes).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    assert_eq!(serde_json::to_vec(&loaded).unwrap(), bytes);
    sweep("doc legacy names with controls", bytes);
}
