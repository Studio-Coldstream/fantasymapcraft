//! [`Patch::apply_all`] puts restores and removals on the map in batches: held here to what the same patches give one by one, on
//! scripts that meet each refusal in the middle of a batch.

use std::collections::BTreeSet;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerId, LayerTarget, Map, MapKind, NodeKind, ObjectContent, Payload, WallPlan};
use fantasymapcraft_format::{Patch, Target};

use crate::{every_kind, instance, land, lines_and_labels, meta};

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % n
    }

    fn pick<T: Clone>(&mut self, of: &[T]) -> Option<T> {
        (!of.is_empty()).then(|| of[self.below(of.len())].clone())
    }
}

fn id(raw: u64) -> ObjectId {
    ObjectId::from_raw(raw).unwrap()
}

/// The user layers of `map` with their core layers' kinds.
fn layers(map: &Map) -> Vec<(CoreKind, LayerId, Vec<ObjectId>)> {
    map.layers()
        .iter()
        .flat_map(|c| c.nodes.iter().filter(|n| matches!(n.kind, NodeKind::Layer { .. })).map(|n| (c.kind, n.id, n.objects().to_vec())))
        .collect()
}

/// A World map with every kind of object, some trees, a locked one among them and a locked layer with a symbol in it; or a Battle map
/// with a wall plan and symbols.
fn start(kind: MapKind, planned: bool, bk: &mut Bookkeeping) -> Map {
    let walls = |plan| ObjectContent::new("Rooms and walls", Payload::WallPlan(plan));
    if kind == MapKind::Battle {
        let map = Map::new(meta(kind), bk).unwrap();
        let (map, _) = map.with_new_objects(CoreKind::BattleWalls, None, (0..12).map(|i| instance(i, None)).collect(), bk).unwrap();
        // Every other one has a plan already.
        return if planned { map.with_new_object(CoreKind::BattleWalls, None, walls(crate::spec::wall_plan()), bk).unwrap().0 } else { map };
    }
    let map = every_kind(bk);
    let mut trees: Vec<_> = (0..24).map(|i| instance(i, None)).collect();
    trees[5].locked = true;
    let (map, _) = map.with_new_objects(CoreKind::WorldTerrain, None, trees, bk).unwrap();
    let (map, held) = map.with_new_node(CoreKind::WorldPlaces, None, "Held", false, bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldPlaces, Some(held), instance(7, None), bk).unwrap();
    map.with_locked(LayerTarget::Node(held), true).unwrap()
}

/// New content for core layer `core`; its nested ids from `ids`, the ids it names past every id of the map.
fn content(core: CoreKind, dice: &mut Dice, ids: &mut Bookkeeping) -> ObjectContent {
    match core {
        CoreKind::WorldLand => land(ids, 64 * dice.below(100) as i64, 64),
        CoreKind::WorldWater if dice.below(2) == 0 => lines_and_labels(id(20_000 + dice.below(5_000) as u64))[0].1.clone(),
        CoreKind::WorldWater => land(ids, 0, 64),
        CoreKind::BattleWalls if dice.below(4) == 0 => {
            // One `doc` takes and `battle` does not, or an empty one.
            let mut plan = WallPlan::empty(16);
            if dice.below(2) == 0 {
                plan = crate::spec::wall_plan();
                plan.walls.remove(0);
            }
            ObjectContent::new("Rooms", Payload::WallPlan(plan))
        }
        _ => {
            let mut c = instance(dice.below(100) as i64, None);
            if dice.below(60) == 0
                && let Payload::Instance { xform, .. } = &mut c.payload
            {
                xform.scale = 0; // refused
            }
            c
        }
    }
}

/// A script on `map`: runs of removals and of restores to one layer, most of each the map takes, some it refuses; the script goes on
/// after those, so a batch that looks further than the first refusal is seen.
fn script(map: &Map, dice: &mut Dice, ids: &mut Bookkeeping) -> Vec<Patch> {
    let mut now = map.clone();
    let mut bk = Bookkeeping::default();
    let mut gone: Vec<(LayerId, ObjectId, ObjectContent)> = Vec::new();
    let mut out: Vec<Patch> = Vec::new();
    let groups: Vec<LayerId> = map.layers().iter().flat_map(|c| &c.nodes).filter(|n| matches!(n.kind, NodeKind::Group)).map(|n| n.id).collect();
    let nested: Vec<ObjectId> = map.objects().iter().flat_map(|o| o.payload().nested_ids().collect::<Vec<_>>()).collect();
    let held = layers(map)
        .iter()
        .find(|l| l.0 == CoreKind::WorldPlaces && l.2.len() == 1 && map.layer(l.0).is_some_and(|c| c.is_locked(l.1)))
        .map_or(LayerId(id(9_998)), |l| l.1);
    let poison = 8 + dice.below(200);
    // Layers whose content [`content`] makes; removals go anywhere.
    let filled = [CoreKind::WorldLand, CoreKind::WorldWater, CoreKind::WorldTerrain, CoreKind::WorldPlaces, CoreKind::BattleWalls];
    for _ in 0..2 + dice.below(5) {
        let all = layers(&now);
        let removing = dice.below(2) == 0;
        let all: Vec<_> = all.into_iter().filter(|l| filled.contains(&l.0) && l.1 != held).collect();
        let (core, mut layer, _) = dice.pick(&all).unwrap();
        if dice.below(poison) == 0 {
            layer = dice.pick(&groups).filter(|_| dice.below(2) == 0).unwrap_or(LayerId(id(9_998)));
        }
        if dice.below(poison) < 3 {
            let target = if dice.below(2) == 0 { Target::Node(layer) } else { Target::Core(core) };
            let lock = Patch::Locked { target, locked: true };
            now = lock.apply(Some(&now), &mut bk).unwrap_or(now);
            out.push(lock);
        }
        for _ in 0..1 + dice.below(12) {
            let odd = dice.below(poison) == 0;
            let everything: Vec<ObjectId> = layers(&now).into_iter().flat_map(|l| l.2).collect();
            let free: Vec<ObjectId> =
                layers(&now).into_iter().filter(|l| l.1 != held).flat_map(|l| l.2).filter(|id| !now.object(*id).unwrap().content().locked).collect();
            let patch = if removing {
                let id = match dice.pick(&free) {
                    Some(id) if !odd => id,
                    // Any, locked ones among them; one that is gone, or that never was.
                    _ if dice.below(2) == 0 => dice.pick(&everything).unwrap_or(id(9_999)),
                    _ => dice.pick(&gone).map_or(id(9_999), |g| g.1),
                };
                Patch::ObjectRemove { id }
            } else {
                let count = layers(&now).iter().find(|l| l.1 == layer).map_or(0, |l| l.2.len());
                let of_layer: Vec<_> = gone.iter().filter(|g| g.0 == layer).cloned().collect();
                let (mut object, mut content) = match dice.pick(&of_layer) {
                    Some((_, id, content)) if dice.below(3) != 0 => (id, content),
                    _ => (id(5_000 + dice.below(5_000) as u64), content(core, dice, ids)),
                };
                // Ascending as an undo's are, or anywhere.
                let mut index = if dice.below(3) == 0 { dice.below(count + 1) } else { count };
                if odd {
                    match dice.below(6) {
                        0 => index = count + 1,
                        1 => object = ObjectId::derived(object, fantasymapcraft_base::CommandId::new(3).unwrap(), 0),
                        2 => object = dice.pick(&everything).unwrap_or(object),
                        3 => object = dice.pick(&nested).unwrap_or(object),
                        4 => object = layer.0,
                        // Held already by the map, or by one the batch put there.
                        _ => content = dice.pick(&now.objects().iter().map(|o| o.content().clone()).collect::<Vec<_>>()).unwrap_or(content),
                    }
                }
                Patch::ObjectRestore { layer, index: index as u32, id: object, content }
            };
            if let Ok(next) = patch.apply(Some(&now), &mut bk) {
                match &patch {
                    Patch::ObjectRemove { id } => {
                        let from = layers(&now).into_iter().find(|l| l.2.contains(id)).unwrap().1;
                        gone.push((from, *id, now.object(*id).unwrap().content().clone()));
                    }
                    Patch::ObjectRestore { id, .. } => gone.retain(|g| g.1 != *id),
                    _ => {}
                }
                now = next;
            }
            out.push(patch);
        }
    }
    out
}

/// Bytes, hash, order, ids passed, each object's generation, the first refusal and what it leaves behind are those of one patch after
/// the other; and the scripts are shown to meet every refusal inside a batch, not only as its first patch.
#[test]
fn batches_of_restores_and_removals_are_what_one_patch_after_another_gives() {
    let mut met = BTreeSet::new();
    let mut taken = 0;
    for round in 0..3_000_u64 {
        let kind = if round % 4 == 0 { MapKind::Battle } else { MapKind::World };
        let mut dice = Dice(round.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut bk = Bookkeeping::default();
        let map = start(kind, round % 8 == 0, &mut bk);
        let mut nested = Bookkeeping::default();
        nested.ids.raise_floor(10_000);
        let patches = script(&map, &mut dice, &mut nested);

        let (mut one_bk, mut one, mut refusal) = (bk.clone(), map.clone(), None);
        for (i, p) in patches.iter().enumerate() {
            match p.apply(Some(&one), &mut one_bk) {
                Ok(next) => one = next,
                Err(e) => {
                    let same_run = |q: Option<&Patch>| match (q, p) {
                        (Some(Patch::ObjectRemove { .. }), Patch::ObjectRemove { .. }) => true,
                        (Some(Patch::ObjectRestore { layer: a, .. }), Patch::ObjectRestore { layer: b, .. }) => a == b,
                        _ => false,
                    };
                    let error = format!("{e:?}");
                    if same_run(i.checked_sub(1).and_then(|i| patches.get(i))) || same_run(patches.get(i + 1)) {
                        let what = if matches!(p, Patch::ObjectRemove { .. }) { "remove" } else { "restore" };
                        met.insert(format!("{what}: {error}"));
                    }
                    refusal = Some(error);
                    break;
                }
            }
        }
        let mut all_bk = bk.clone();
        let all = Patch::apply_all(&patches, &map, &mut all_bk, &mut Map::with_object);
        assert_eq!(all.as_ref().err().map(|e| format!("{e:?}")), refusal, "round {round}: the first refusal");
        assert_eq!(all_bk.ids.floor(), one_bk.ids.floor(), "round {round}: ids passed");
        assert_eq!(all_bk.generations.issue().unwrap().get(), one_bk.generations.issue().unwrap().get(), "round {round}: generations");
        if let Ok(all) = all {
            taken += 1;
            assert_eq!(all.semantic_hash(), one.semantic_hash(), "round {round}");
            assert_eq!(serde_json::to_vec(&all).unwrap(), serde_json::to_vec(&one).unwrap(), "round {round}");
            for (a, b) in all.objects().iter().zip(one.objects().iter()) {
                assert_eq!((a.id(), a.generation().get()), (b.id(), b.generation().get()), "round {round}");
            }
        }
    }
    // `Plan` is `battle`'s: a wall plan `doc` takes and it does not.
    let expected = [
        "remove: Doc(Locked { what: \"layer\" })",
        "remove: Doc(Locked { what: \"object\" })",
        "remove: Doc(UnknownObject",
        "restore: Doc(DuplicateId",
        "restore: Doc(Locked { what: \"layer\" })",
        "restore: Doc(OutOfRange { field: \"instance scale\" })",
        "restore: Doc(OutOfRange { field: \"object position\" })",
        "restore: Doc(Refused",
        "restore: Doc(UnknownLayer",
        "restore: Doc(WallPlan",
        "restore: Doc(WrongNodeKind",
        "restore: Plan(",
    ];
    let missing: Vec<_> = expected.iter().filter(|e| !met.iter().any(|m| m.starts_with(**e))).collect();
    assert!(taken > 300 && missing.is_empty(), "{taken} scripts taken whole; refusals not met beside others: {missing:?}");
}
