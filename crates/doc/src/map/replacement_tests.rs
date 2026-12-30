use super::*;
use crate::{PlacementOverrides, SymbolChoice, Xform};

pub(super) fn symbols(n: usize) -> (Map, Bookkeeping, Vec<ObjectId>) {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([7; 16]),
        kind: MapKind::World,
        title: "Test".into(),
        extent: GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(1 << 20, 1 << 20)),
        seed: Seed(42),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let content = ObjectContent::new(
        "Tree",
        Payload::Instance {
            choice: SymbolChoice::Slot { slot: RefId::new("tree.conifer").unwrap(), variant_seed: Seed(5) },
            xform: Xform::at(GridPoint::new(0, 0)),
            area: None,
            placement: PlacementOverrides::default(),
        },
    );
    let (map, ids) = map.with_new_objects(CoreKind::WorldTerrain, None, vec![content; n], &mut bk).unwrap();
    (map, bk, ids)
}

#[test]
fn replacing_a_plain_symbol_collects_no_unrelated_ids() {
    let collected = |n| {
        let (map, _, ids) = symbols(n);
        let mut work = 0;
        map.check_replacement_ids(ids[0], map.object(ids[0]).unwrap().content(), &mut work).unwrap();
        work
    };
    assert_eq!(collected(1), collected(200), "unrelated symbols add no collision-check work");
}

/// The former replacement route, retained as an oracle for seeded edits and refusals.
fn old_replace(map: &Map, id: ObjectId, content: ObjectContent, bk: &mut Bookkeeping) -> Result<Map, DocError> {
    let old = map.objects.get(id).ok_or(DocError::UnknownObject { id })?;
    map.check_object_unlocked(id)?;
    if old.content.locked && content != (ObjectContent { locked: false, ..old.content.clone() }) {
        return Err(DocError::Locked { what: "object" });
    }
    let (i, _) = map.place_of(id).ok_or(DocError::UnknownObject { id })?;
    let core = map.layers.get(i).map(|c| c.kind).ok_or(DocError::UnknownObject { id })?;
    let kind = content.payload.kind();
    if !holds(core, &content.payload) {
        return Err(DocError::Refused { layer: core, kind });
    }
    content.validate(&map.meta.limits)?;
    map.check_one_plan(&content, Some(id))?;
    check_nested(&map.ids_in_use(Some(id)), &content)?;
    let mut objects = map.objects.clone();
    objects.insert(Arc::new(Object::new(id, bk.generations.issue()?, content)));
    Ok(Map { objects, ..map.clone() })
}

#[test]
fn seeded_symbol_replacements_match_the_former_route_byte_for_byte() {
    let (mut map, mut bk, ids) = symbols(40);
    let mut seed = 0x5eed_u64;
    for _ in 0..400 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let id = ids[(seed >> 32) as usize % ids.len()];
        let mut content = map.object(id).unwrap().content().clone();
        if let Payload::Instance { xform, placement, .. } = &mut content.payload {
            xform.x = (seed >> 16) as i32 as i64;
            xform.flip = seed & 1 == 0;
            if seed & 7 == 0 {
                xform.scale = 0;
            }
            placement.pinned = seed & 2 == 0;
        }
        content.locked = seed & 4 == 0;
        let mut former = bk.clone();
        let a = map.with_object(id, content.clone(), &mut bk);
        let b = old_replace(&map, id, content, &mut former);
        match (a, b) {
            (Ok(a), Ok(b)) => {
                assert_eq!(a.semantic_hash(), b.semantic_hash());
                assert_eq!(serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&b).unwrap());
                for object in a.objects.iter() {
                    assert_eq!(object.generation().get(), b.object(object.id()).unwrap().generation().get());
                }
                map = a;
            }
            (Err(a), Err(b)) => assert_eq!(a, b),
            pair => panic!("replacement routes disagree: {pair:?}"),
        }
    }
}
