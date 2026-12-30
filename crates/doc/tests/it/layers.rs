//! Core layers: fixed per kind, stable, and checked on every edit and on reading.

use std::collections::BTreeSet;

use fantasymapcraft_doc::layer::MAX_GROUP_DEPTH;
use fantasymapcraft_doc::{Bookkeeping, CoreKind, CoreLayer, DocError, LayerId, LoadedMap, Map, MapKind};

use crate::{land, new_map, world};

#[test]
fn core_layers_are_fixed_per_kind_with_stable_ids() {
    let mut bk = Bookkeeping::default();
    // The World set and order are the owner's (D21).
    let world_ids: Vec<&str> = MapKind::World.core_kinds().iter().map(|k| k.id()).collect();
    assert_eq!(world_ids, ["world.paper", "world.land", "world.water", "world.terrain", "world.places", "world.realms", "world.names", "world.finish"]);
    let mut ids = BTreeSet::new();
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let map = new_map(kind, &mut bk);
        let kinds = |m: &fantasymapcraft_doc::Map| m.layers().iter().map(|l| l.kind).collect::<Vec<CoreKind>>();
        assert_eq!(kinds(&map), kind.first_core_kinds(), "a new {kind:?} map has the layers it is made with");
        let map = crate::full_map(kind, &mut bk);
        assert_eq!(kinds(&map), kind.core_kinds(), "with those it lacked, each in its place");
        for &core in kind.core_kinds() {
            assert_eq!(core.map_kind(), kind);
            assert!(ids.insert(core.id()), "{} is unique", core.id());
            assert_eq!(CoreKind::from_id(core.id()), Some(core));
            assert_eq!(serde_json::to_value(core).unwrap(), core.id(), "stored as its stable id");
            let layer = map.layer(core).unwrap();
            assert!(layer.node(layer.insert_into).is_some(), "each core layer has a user layer to insert into");
        }
    }
    assert_eq!(ids.len(), CoreKind::ALL.len());
}

#[test]
fn a_core_layer_refuses_content_it_does_not_take() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let refused = map.with_new_object(CoreKind::WorldNames, None, land(&mut bk, 0, 64), &mut bk);
    assert!(matches!(refused, Err(DocError::Refused { layer: CoreKind::WorldNames, .. })));
    assert!(matches!(map.with_new_object(CoreKind::CityGround, None, land(&mut bk, 0, 64), &mut bk), Err(DocError::WrongCoreLayers { .. })));

    // Reading refuses it too.
    let mut text = serde_json::to_value(&map).unwrap();
    let names = MapKind::World.core_kinds().iter().position(|k| *k == CoreKind::WorldNames).unwrap();
    text["objects"][0]["layer"] = text["layers"][names]["nodes"][0]["id"].clone();
    assert!(serde_json::from_value::<LoadedMap>(text).is_err(), "an object moved into Names is refused");
}

#[test]
fn objects_and_nodes_name_only_layers_and_groups_that_exist() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let (map, group) = map.with_new_node(CoreKind::WorldWater, None, "Seas", true, &mut bk).unwrap();
    let (map, _) = map.with_new_node(CoreKind::WorldWater, Some(group), "Bays", false, &mut bk).unwrap();
    let text = serde_json::to_value(&map).unwrap();
    assert!(serde_json::from_value::<LoadedMap>(text.clone()).is_ok());
    let water = MapKind::World.core_kinds().iter().position(|k| *k == CoreKind::WorldWater).unwrap();
    // The water layer's nodes: its own user layer, the group, the user layer in the group.
    let n = text["layers"][water]["nodes"].as_array().unwrap().clone();

    let mut child_first = text.clone();
    child_first["layers"][water]["nodes"] = serde_json::json!([n[0], n[2], n[1]]);
    let mut parent_is_layer = text.clone();
    parent_is_layer["layers"][water]["nodes"][2]["parent"] = n[0]["id"].clone();
    let mut unknown_parent = text.clone();
    unknown_parent["layers"][water]["nodes"][2]["parent"] = serde_json::json!(999_999);
    let mut self_parent = text.clone();
    self_parent["layers"][water]["nodes"][1]["parent"] = text["layers"][water]["nodes"][1]["id"].clone();
    let mut into_group = text.clone();
    into_group["objects"][0]["layer"] = serde_json::to_value(group).unwrap();
    let mut into_nowhere = text.clone();
    into_nowhere["objects"][0]["layer"] = serde_json::json!(999_999);
    let mut placed_twice = text.clone();
    let again = placed_twice["objects"][0].clone();
    placed_twice["objects"].as_array_mut().unwrap().push(again);
    for (what, bad) in [
        ("a child before its parent", child_first),
        ("a user layer as parent", parent_is_layer),
        ("an unknown parent", unknown_parent),
        ("a group its own parent", self_parent),
        ("an object in a group", into_group),
        ("an object in no layer", into_nowhere),
        ("an object placed twice", placed_twice),
    ] {
        assert!(serde_json::from_value::<LoadedMap>(bad).is_err(), "{what} is refused");
    }
}

#[test]
fn a_map_without_its_exact_core_layers_is_refused() {
    let mut bk = Bookkeeping::default();
    let text = serde_json::to_value(world(&mut bk)).unwrap();
    assert!(serde_json::from_value::<LoadedMap>(text.clone()).is_ok());

    let mut swapped = text.clone();
    swapped["layers"].as_array_mut().unwrap().swap(1, 2);
    let mut dropped = text.clone();
    dropped["layers"].as_array_mut().unwrap().pop();
    let mut other_kind = text.clone();
    other_kind["meta"]["kind"] = "city".into();
    for (what, bad) in [("swapped", swapped), ("dropped", dropped), ("other kind", other_kind)] {
        assert!(serde_json::from_value::<LoadedMap>(bad).is_err(), "{what} core layers are refused");
    }
}

#[test]
fn groups_nest_only_as_deep_as_allowed() {
    let mut bk = Bookkeeping::default();
    let mut map = new_map(MapKind::World, &mut bk);
    let mut parent = None;
    for _ in 0..MAX_GROUP_DEPTH {
        let (next, group) = map.with_new_node(CoreKind::WorldLand, parent, "Group", true, &mut bk).unwrap();
        (map, parent) = (next, Some(group));
    }
    assert!(map.with_new_node(CoreKind::WorldLand, parent, "Deepest", false, &mut bk).is_ok());
    assert!(matches!(map.with_new_node(CoreKind::WorldLand, parent, "Too deep", true, &mut bk), Err(DocError::TooDeep { .. })));
    // A user layer cannot hold layers.
    let insert = map.layer(CoreKind::WorldLand).unwrap().insert_into;
    assert!(matches!(map.with_new_node(CoreKind::WorldLand, Some(insert), "Inside", false, &mut bk), Err(DocError::WrongNodeKind { .. })));
}

#[test]
fn only_empty_unlocked_nodes_are_removed_and_moves_keep_groups_before_their_nodes() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let (map, group) = map.with_new_node(CoreKind::WorldWater, None, "Seas", true, &mut bk).unwrap();
    let (map, bays) = map.with_new_node(CoreKind::WorldWater, Some(group), "Bays", false, &mut bk).unwrap();
    let water = map.layer(CoreKind::WorldWater).unwrap().insert_into;
    let land_layer = map.layer(CoreKind::WorldLand).unwrap().insert_into;

    // A group with a node in it, a layer with objects and the insert layer stay.
    assert!(matches!(map.without_node(group), Err(DocError::NotEmpty { .. })));
    assert!(matches!(map.without_node(land_layer), Err(DocError::NotEmpty { .. })));
    assert!(matches!(map.without_node(water), Err(DocError::NotEmpty { .. })));
    // A locked group protects what is in it.
    let locked = map.with_locked(fantasymapcraft_doc::LayerTarget::Node(group), true).unwrap();
    assert!(matches!(locked.without_node(bays), Err(DocError::Locked { .. })));
    assert!(matches!(locked.with_node_moved(bays, 0), Err(DocError::Locked { .. })));

    // Emptied from the inside out, the group goes; the edit leaves the old version as it was.
    let fewer = map.without_node(bays).unwrap().without_node(group).unwrap();
    assert!(fewer.layer(CoreKind::WorldWater).unwrap().node(group).is_none());
    assert!(map.layer(CoreKind::WorldWater).unwrap().node(bays).is_some());
    assert_ne!(fewer.semantic_hash(), map.semantic_hash());

    // A node in a group cannot go below its group; the group can go above its own layer.
    assert!(map.with_node_moved(bays, 0).is_err());
    assert!(map.with_node_moved(bays, 3).is_err(), "past the end");
    let moved = map.with_node_moved(water, 2).unwrap();
    let order: Vec<_> = moved.layer(CoreKind::WorldWater).unwrap().nodes.iter().map(|n| n.id).collect();
    assert_eq!(order, [group, bays, water]);
    assert_ne!(moved.semantic_hash(), map.semantic_hash(), "the order is content");
}

/// The nodes of the land layer, by id.
fn listed(map: &Map) -> Vec<LayerId> {
    map.layer(CoreKind::WorldLand).unwrap().nodes.iter().map(|n| n.id).collect()
}

/// A World map whose land layer has some 12 layers and groups, each put into one of the groups before it or none, on top of the
/// list or, `whole`, in its place in its group; and which of the layers have land on them.
fn some_tree(seed: u64, whole: bool, bk: &mut Bookkeeping) -> Map {
    // Draws below `n`: a multiplicative congruential generator is mixed enough for a dozen of them.
    let mut state = seed * 2 + 1;
    let mut below = |n: usize| {
        state = state.wrapping_mul(0xDA94_2042_E4DD_58B5);
        usize::try_from((state >> 40) % u64::try_from(n).unwrap()).unwrap()
    };
    let mut map = new_map(MapKind::World, bk);
    let mut groups = vec![None];
    for i in 0..12 {
        let (parent, group) = (groups[below(groups.len())], below(3) == 0);
        let end = parent.map_or(i + 1, |p| map.layer(CoreKind::WorldLand).unwrap().block(p).map_or(i + 1, |b| b.end));
        let Ok((next, id)) = map.with_new_node(CoreKind::WorldLand, parent, format!("{i}"), group, bk) else { break };
        map = if whole { next.with_node_moved(id, end).unwrap() } else { next };
        if group {
            groups.push(Some(id));
        } else if below(3) > 0 {
            map = map.with_new_object(CoreKind::WorldLand, Some(id), land(bk, 0, 64), bk).unwrap().0;
        }
    }
    map
}

/// #175: a layer or group is moved with all that is in it to any place beside one of its own group, by steps that are each a list
/// `doc` takes, and to no other place.
#[test]
fn a_group_moves_whole_and_to_no_place_between_the_layers_of_another() {
    let (mut moved, mut refused) = (0, 0);
    for seed in 0..60 {
        let mut bk = Bookkeeping::default();
        let map = some_tree(seed, true, &mut bk);
        assert_eq!(map.check_groups(), Ok(()));
        let core = map.layer(CoreKind::WorldLand).unwrap();
        for node in &core.nodes {
            let block = core.block(node.id).unwrap();
            let own: Vec<LayerId> = core.nodes[block.clone()].iter().map(|n| n.id).collect();
            let rest: Vec<LayerId> = listed(&map).into_iter().filter(|n| !own.contains(n)).collect();
            for to in 0..=core.nodes.len() {
                // The list it is to become, judged by itself.
                let mut want = rest.clone();
                want.splice(to.min(rest.len())..to.min(rest.len()), own.iter().copied());
                let nodes = want.iter().map(|id| core.node(*id).unwrap().clone()).collect();
                let target = CoreLayer { nodes, ..core.clone() };
                let fits = to <= rest.len() && target.validate().is_ok() && target.check_groups().is_ok();
                match core.block_moves(node.id, to) {
                    Ok(steps) => {
                        assert!(fits, "seed {seed}: {} at {to}", node.name);
                        let after = steps.into_iter().fold(map.clone(), |m, (id, to)| m.with_node_moved(id, to).unwrap());
                        assert_eq!(listed(&after), want, "seed {seed}: {} at {to}", node.name);
                        moved += 1;
                    }
                    Err(_) => {
                        assert!(!fits, "seed {seed}: {} at {to} was refused", node.name);
                        refused += 1;
                    }
                }
            }
        }
    }
    assert!(moved > 100 && refused > 100, "both came up: {moved}, {refused}");
}

/// The layers with something drawn on them, from bottom to top.
fn painted(map: &Map) -> Vec<LayerId> {
    map.layer(CoreKind::WorldLand).unwrap().nodes.iter().filter(|n| !n.objects().is_empty()).map(|n| n.id).collect()
}

/// #175: groups that lay apart in a draft's map are together after it is put right, nothing in them or of them lost, and it is said
/// exactly where what is drawn over what changed.
#[test]
fn groups_that_lay_apart_are_put_together_and_what_that_changes_is_said() {
    let (mut silent, mut said) = (0, 0);
    for seed in 0..400 {
        let mut bk = Bookkeeping::default();
        let map = some_tree(seed, false, &mut bk);
        let (whole, gathered) = map.with_groups_together();
        whole.validate().unwrap();
        assert_eq!(whole.check_groups(), Ok(()), "seed {seed}");
        let sorted = |m: &Map| {
            let mut nodes = m.layer(CoreKind::WorldLand).unwrap().nodes.clone();
            nodes.sort_by_key(|n| n.id);
            nodes
        };
        assert_eq!(sorted(&whole), sorted(&map), "seed {seed}: only the order is another");
        assert_eq!(gathered.is_empty(), map.check_groups().is_ok(), "seed {seed}");
        assert_eq!(whole.with_groups_together().1, [], "seed {seed}: once is enough");
        let same = painted(&whole) == painted(&map);
        // Two groups may each undo what the other changed: then more is said than is so, never less.
        if !same {
            assert!(gathered.iter().any(|g| g.seen), "seed {seed}: a change that is not said");
            said += 1;
        } else if !gathered.is_empty() {
            silent += usize::from(gathered.iter().all(|g| !g.seen));
        }
    }
    assert!(silent > 20 && said > 20, "both came up: {silent}, {said}");
}

/// #175: the group's layers go to where the fewest drawn ones change places: to the place that every other place for them loses against.
#[test]
fn a_group_is_put_together_where_the_fewest_drawn_layers_change_places() {
    for seed in 0..64_u32 {
        let mut bk = Bookkeeping::default();
        let mut map = new_map(MapKind::World, &mut bk);
        let (next, group) = map.with_new_node(CoreKind::WorldLand, None, "Group", true, &mut bk).unwrap();
        map = next;
        // One layer for each of six bits: in the group or not; every one drawn.
        for i in 0..6 {
            let parent = (seed >> i & 1 == 1).then_some(group);
            let (next, id) = map.with_new_node(CoreKind::WorldLand, parent, format!("{i}"), false, &mut bk).unwrap();
            map = next.with_new_object(CoreKind::WorldLand, Some(id), land(&mut bk, 0, 64), &mut bk).unwrap().0;
        }
        let before = painted(&map);
        let core = map.layer(CoreKind::WorldLand).unwrap();
        let (own, others): (Vec<LayerId>, Vec<LayerId>) = before.iter().partition(|id| core.node(**id).unwrap().parent.is_some());
        let changes = |after: &[LayerId]| {
            let at = |list: &[LayerId], id: &LayerId| list.iter().position(|n| n == id).unwrap();
            let pairs = own.iter().flat_map(|a| others.iter().map(move |b| (a, b)));
            pairs.filter(|(a, b)| (at(&before, a) < at(&before, b)) != (at(after, a) < at(after, b))).count()
        };
        let best = (0..=others.len()).map(|to| changes(&[&others[..to], &own, &others[to..]].concat())).min().unwrap();
        assert_eq!(changes(&painted(&map.with_groups_together().0)), best, "seed {seed}");
    }
}
