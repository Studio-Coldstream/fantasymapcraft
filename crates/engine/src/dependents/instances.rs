//! One step's instance membership, updated from accepted patches, never from another map walk.
use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{Map, Payload};
use fantasymapcraft_format::Patch;

#[derive(Debug, Default)]
pub struct InstanceIndex {
    data: std::cell::OnceCell<Membership>,
}

impl InstanceIndex {
    /// Walks the map once, counting object visits independently of the step's allowance.
    pub fn new_counting(map: &Map, visits: &mut u64) -> Self {
        Self { data: std::cell::OnceCell::from(Membership::build(map, visits)) }
    }

    /// Builds membership immediately, for a caller that has already charged its scan.
    pub fn new(map: &Map) -> Self {
        Self::new_counting(map, &mut 0)
    }

    /// The owner's instance IDs in ID order. A default index first scans here, after the caller's charge.
    pub fn ids<'a>(&'a self, map: &Map, owner: ObjectId) -> impl Iterator<Item = ObjectId> + use<'a> {
        let data = self.data.get_or_init(|| Membership::build(map, &mut 0));
        data.members.get(&owner).into_iter().flat_map(|ids| ids.iter().copied())
    }

    /// An unbuilt table needs no update: its first lookup reads the then-current map.
    pub(super) fn follow(&mut self, patches: &[Patch], map: &Map) {
        if let Some(data) = self.data.get_mut() {
            data.follow(patches, map);
        }
    }
}

#[derive(Debug, Default)]
struct Membership {
    owners: BTreeMap<ObjectId, ObjectId>,
    members: BTreeMap<ObjectId, BTreeSet<ObjectId>>,
}

impl Membership {
    fn build(map: &Map, visits: &mut u64) -> Self {
        let mut data = Self::default();
        for object in map.objects().iter() {
            *visits = visits.saturating_add(1);
            if let Payload::Instance { area: Some((owner, _)), .. } = object.payload() {
                data.assign(object.id(), Some(*owner));
            }
        }
        data
    }

    fn assign(&mut self, id: ObjectId, owner: Option<ObjectId>) {
        if self.owners.get(&id).copied() == owner {
            return;
        }
        if let Some(old) = self.owners.remove(&id)
            && let Some(ids) = self.members.get_mut(&old)
        {
            ids.remove(&id);
            if ids.is_empty() {
                self.members.remove(&old);
            }
        }
        if let Some(owner) = owner {
            self.owners.insert(id, owner);
            self.members.entry(owner).or_default().insert(id);
        }
    }

    /// `patches` is the accepted suffix since the index was last brought up to `map`.
    fn follow(&mut self, patches: &[Patch], map: &Map) {
        for patch in patches {
            let id = match patch {
                Patch::ObjectInsert { id, .. } | Patch::ObjectRestore { id, .. } | Patch::ObjectReplace { id, .. } | Patch::ObjectRemove { id } => *id,
                _ => continue,
            };
            let owner = match map.object(id).map(|o| o.payload()) {
                Some(Payload::Instance { area: Some((owner, _)), .. }) => Some(*owner),
                _ => None,
            };
            self.assign(id, owner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::{Limits, MapId, Seed};
    use fantasymapcraft_doc::{Bookkeeping, CoreKind, MapKind, MapMeta, ObjectContent, PlacementOverrides, RefId, SlotKey, SymbolChoice, Xform};
    use fantasymapcraft_geom::{GridPoint, GridRect};

    #[test]
    fn accepted_prefix_changes_are_seen_by_later_plans() {
        let id = |n| ObjectId::from_raw(n).unwrap();
        let (a, b) = (id(10_000), id(10_001));
        let content = |owner: Option<ObjectId>| {
            ObjectContent::new(
                "Tree",
                Payload::Instance {
                    choice: SymbolChoice::Slot { slot: RefId::new("tree.conifer").unwrap(), variant_seed: Seed(5) },
                    xform: Xform::at(GridPoint::new(0, 0)),
                    area: owner.map(|owner| (owner, SlotKey { cell: [0, 0], ordinal: 0 })),
                    placement: PlacementOverrides::default(),
                },
            )
        };
        let mut bk = Bookkeeping::default();
        let map = Map::new(
            MapMeta {
                id: MapId::from_bytes([6; 16]),
                kind: MapKind::World,
                title: "Test".into(),
                extent: GridRect::new(GridPoint::new(-100000, -100000), GridPoint::new(100000, 100000)),
                seed: Seed(5),
                grid: None,
                min_feature_mu: 0.5,
                limits: Limits::default(),
            },
            &mut bk,
        )
        .unwrap();
        let layer = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
        let (map, ids) =
            map.with_new_objects(CoreKind::WorldTerrain, None, vec![content(Some(a)), content(Some(a)), content(Some(b)), content(Some(a))], &mut bk).unwrap();
        let patches = vec![
            Patch::ObjectReplace { id: ids[0], content: content(Some(b)) },
            Patch::ObjectRemove { id: ids[1] },
            // Back in another fill, and one that stays away.
            Patch::ObjectRestore { layer, index: 0, id: ids[1], content: content(Some(b)) },
            Patch::ObjectRemove { id: ids[3] },
            Patch::ObjectReplace { id: ids[2], content: content(None) },
            Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer: Some(layer), id: id(10_003), content: content(Some(b)) },
        ];
        let after = Patch::apply_all(&patches, &map, &mut bk, &mut Map::with_object).unwrap();
        for mut index in [InstanceIndex::new(&map), InstanceIndex::default()] {
            // The removals alone, then the rest: a plan may come between any two.
            let first = Patch::apply_all(&patches[..2], &map, &mut Bookkeeping::default(), &mut Map::with_object).unwrap();
            index.follow(&patches[..2], &first);
            assert_eq!(index.ids(&first, a).collect::<Vec<_>>(), [ids[3]]);
            index.follow(&patches[2..], &after);
            for owner in [a, b] {
                let scanned: BTreeSet<_> = after
                    .objects()
                    .iter()
                    .filter(|o| matches!(o.payload(),Payload::Instance {area:Some((fill,_)),..} if *fill==owner))
                    .map(|o| o.id())
                    .collect();
                assert_eq!(index.ids(&after, owner).collect::<BTreeSet<_>>(), scanned);
            }
        }
    }
}
