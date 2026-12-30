//! Core layers that come into a map with the edit that first needs them (docs/map-format.md 4.5, 5.2; D338).

use fantasymapcraft_doc::{Bookkeeping, CoreKind, DocError, LayerId, LayerTarget, LoadedMap, Map, MapKind};
use fantasymapcraft_format::{Build, FormatError, Patch, diff};

use crate::{instance, meta};

/// A new id, as an edit allocates it.
fn id(bk: &mut Bookkeeping) -> LayerId {
    LayerId(bk.ids.allocate().unwrap())
}

/// A Battle map as it comes from version 1, then with more and more in the layers it lacked.
fn versions(bk: &mut Bookkeeping) -> Vec<Map> {
    let map = Map::new(meta(MapKind::Battle), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::BattleProps, None, instance(0, None), bk).unwrap();
    let mut out = vec![map.clone()];
    // The first tree, and more beside it.
    let map = map.with_core(CoreKind::BattleTrees, id(bk)).unwrap();
    let (map, tree) = map.with_new_object(CoreKind::BattleTrees, None, instance(4096, None), bk).unwrap();
    out.push(map.clone());
    let (map, wood) = map.with_new_node(CoreKind::BattleTrees, None, "Wood", true, bk).unwrap();
    let (map, edge) = map.with_new_node(CoreKind::BattleTrees, Some(wood), "Edge", false, bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::BattleTrees, Some(edge), instance(8192, None), bk).unwrap();
    out.push(map.clone());
    // Another, only to hide it; then the first tree gone and what is left faded, renamed and locked.
    let map = map.with_core(CoreKind::BattleTerrain, id(bk)).unwrap().with_visible(LayerTarget::Core(CoreKind::BattleTerrain), false).unwrap();
    out.push(map.clone());
    let own = map.layer(CoreKind::BattleTrees).unwrap().insert_into;
    let map = map.without_object(tree).unwrap().with_node_renamed(own, "Oaks").unwrap().with_node_opacity(own, 40).unwrap();
    let map = map.with_locked(LayerTarget::Core(CoreKind::BattleTrees), true).unwrap();
    out.push(map);
    out
}

#[test]
fn a_layer_comes_with_its_edit_and_goes_with_its_undo() {
    let mut bk = Bookkeeping::default();
    let all = versions(&mut bk);
    let has = |m: &Map| m.layers().iter().map(|l| l.kind.id()).filter(|k| ["battle.terrain", "battle.trees"].contains(k)).collect::<Vec<_>>();
    assert_eq!(
        all.iter().map(has).collect::<Vec<_>>(),
        [&[][..], &["battle.trees"], &["battle.trees"], &["battle.terrain", "battle.trees"], &["battle.terrain", "battle.trees"]]
    );
    let stands = |k| all[4].layers().iter().position(|l| l.kind == k).unwrap();
    assert!(stands(CoreKind::BattleGround) < stands(CoreKind::BattleTerrain) && stands(CoreKind::BattleTerrain) < stands(CoreKind::BattleFloors));
    assert!(stands(CoreKind::BattleProps) < stands(CoreKind::BattleTrees) && stands(CoreKind::BattleTrees) < stands(CoreKind::BattleNotes));
    for (i, from) in all.iter().enumerate() {
        for (j, to) in all.iter().enumerate() {
            let mut map = from.clone();
            for patch in diff(from, to).unwrap() {
                let read = Patch::decode(&patch.encode(Build::Development).unwrap(), Build::Development).unwrap();
                assert_eq!(read, patch);
                map = read.apply(Some(&map), &mut bk).unwrap_or_else(|e| panic!("{i} to {j}: {patch:?}: {e:?}"));
            }
            assert_eq!(map.semantic_hash(), to.semantic_hash(), "{i} to {j}");
            assert_eq!(serde_json::to_vec(&map).unwrap(), serde_json::to_vec(to).unwrap(), "{i} to {j}: the same bytes, so a map without one is as before");
        }
        let read: LoadedMap = serde_json::from_slice(&serde_json::to_vec(from).unwrap()).unwrap();
        assert_eq!(read.meta(), from.meta());
    }
}

/// A list says each layer once, in the kind's order, and has all that a map is made with; nothing else is a layer that is not there.
#[test]
fn a_map_or_a_patch_with_layers_no_edit_gives_is_refused() {
    let mut bk = Bookkeeping::default();
    let all = versions(&mut bk);
    let full = serde_json::to_value(&all[4]).unwrap();
    let list = |edit: &dyn Fn(&mut Vec<serde_json::Value>)| {
        let mut v = full.clone();
        edit(v["layers"].as_array_mut().unwrap());
        serde_json::from_value::<LoadedMap>(v).is_ok()
    };
    assert!(list(&|_| ()));
    // Without the empty one it is another map, as good.
    assert!(list(&|l| l.retain(|c| c["kind"] != "battle.terrain")));
    assert!(!list(&|l| l.retain(|c| c["kind"] != "battle.trees")), "its trees would be nowhere");
    assert!(!list(&|l| l.retain(|c| c["kind"] != "battle.grid")), "every map has the ones it is made with");
    assert!(!list(&|l| l.swap(0, 1)));
    assert!(!list(&|l| l.push(l.iter().find(|c| c["kind"] == "battle.trees").unwrap().clone())));

    let (bare, trees) = (&all[0], &all[1]);
    let new = id(&mut bk);
    let used = trees.layer(CoreKind::BattleTrees).unwrap().insert_into;
    let mut apply = |map: &Map, p: Patch| p.apply(Some(map), &mut bk).map(|_| ());
    apply(bare, Patch::CoreAdd { core: CoreKind::BattleTrees, id: new }).unwrap();
    let wrong = |r: Result<(), FormatError>| assert!(matches!(r, Err(FormatError::Doc(DocError::WrongCoreLayers { .. }))), "{r:?}");
    wrong(apply(trees, Patch::CoreAdd { core: CoreKind::BattleTrees, id: new }));
    wrong(apply(bare, Patch::CoreAdd { core: CoreKind::WorldTerrain, id: new }));
    wrong(apply(bare, Patch::CoreRemove { core: CoreKind::BattleTrees }));
    wrong(apply(bare, Patch::CoreRemove { core: CoreKind::BattleGrid }));
    assert!(matches!(apply(trees, Patch::CoreAdd { core: CoreKind::BattleTerrain, id: used }), Err(FormatError::Doc(DocError::DuplicateId { .. }))));
    assert!(matches!(apply(trees, Patch::CoreRemove { core: CoreKind::BattleTrees }), Err(FormatError::Doc(DocError::NotEmpty { .. }))));
}
