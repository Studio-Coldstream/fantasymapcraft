//! Versions: edits leave the version they start from unchanged, share what they do not touch,
//! give fresh generations, respect locks, and never reuse ids.

use std::sync::Arc;

use fantasymapcraft_base::ObjectId;

use fantasymapcraft_doc::{Bookkeeping, CoreKind, DocError, Generations, LayerTarget, LoadedMap, MapKind, ObjectContent, PaintedKind, Payload};

use crate::{land, new_map, paper, world};

#[test]
fn an_edit_leaves_the_previous_version_unchanged() {
    let mut bk = Bookkeeping::default();
    let before = world(&mut bk);
    let (hash, text) = (before.semantic_hash(), serde_json::to_string(&before).unwrap());
    let first = before.objects().iter().next().unwrap().id();

    let (added, _) = before.with_new_object(CoreKind::WorldLand, None, land(&mut bk, 0, 512), &mut bk).unwrap();
    let edited = added.with_object(first, land(&mut bk, 64, 512), &mut bk).unwrap();
    let removed = edited.without_object(first).unwrap();
    let hidden = removed.with_visible(LayerTarget::Core(CoreKind::WorldLand), false).unwrap();
    let unpapered = hidden.with_paper(None).unwrap();

    assert_ne!(unpapered.semantic_hash(), hash);
    assert_eq!(before.semantic_hash(), hash);
    assert_eq!(serde_json::to_string(&before).unwrap(), text, "the old version is unchanged");
    assert!(before.object(first).is_some() && before.paper().is_some());
    assert_eq!(added.object(first).unwrap().content(), before.object(first).unwrap().content(), "edits after it leave it too");
}

#[test]
fn an_edit_shares_what_it_does_not_touch() {
    let mut bk = Bookkeeping::default();
    let mut map = new_map(MapKind::World, &mut bk);
    for i in 0..600 {
        map = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, i * 16, 8), &mut bk).unwrap().0;
    }
    let target = map.objects().iter().nth(300).unwrap().id();
    let edited = map.with_object(target, land(&mut bk, 0, 4), &mut bk).unwrap();
    assert!(edited.objects().shared_chunks(map.objects()) >= 255, "at most one chunk is copied");
    for (a, b) in map.objects().iter().zip(edited.objects().iter()) {
        assert_eq!(Arc::ptr_eq(a, b), a.id() != target, "only the edited object is new");
    }
}

/// The cost of finding what changed between two versions is known before the scan, exactly,
/// whatever the edit: so a caller can charge the scan first (R5 AD1a), and the cost follows the
/// chunks an edit unshared, not the store's size.
#[test]
fn the_changed_scan_costs_what_was_worked_out_before_it() {
    let mut bk = Bookkeeping::default();
    let mut map = new_map(MapKind::World, &mut bk);
    for i in 0..600 {
        map = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, i * 16, 8), &mut bk).unwrap().0;
    }
    let ids: Vec<ObjectId> = map.objects().iter().map(|o| o.id()).collect();
    let edited = map.with_object(ids[300], land(&mut bk, 0, 4), &mut bk).unwrap();
    let removed = ids[..200].iter().fold(map.clone(), |m, &id| m.without_object(id).unwrap());
    let (grown, _) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, 0, 2), &mut bk).unwrap();
    let empty = new_map(MapKind::World, &mut bk);
    for (what, a, b) in
        [("the same", &map, &map), ("one edit", &map, &edited), ("many removed", &map, &removed), ("one added", &map, &grown), ("from none", &empty, &map)]
    {
        let mut work = 0;
        a.objects().changed_ids_counting(b.objects(), &mut work);
        assert_eq!(a.objects().changed_cost(b.objects()), work, "{what}");
    }
    let mut one = 0;
    map.objects().changed_ids_counting(edited.objects(), &mut one);
    let mut all = 0;
    empty.objects().changed_ids_counting(map.objects(), &mut all);
    // Past the chunk pairs every scan compares, one edit visits its chunk's entries, not the store's.
    let pairs = 1 + fantasymapcraft_doc::store::CHUNKS as u64;
    assert!(one - pairs < (all - pairs) / 10, "one edit costs its chunk, not the store: {one} of {all}");
}

#[test]
fn generations_are_fresh_per_edit_and_kept_by_old_versions() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let id = map.objects().iter().next().unwrap().id();
    let old = map.object(id).unwrap().generation();
    let edited = map.with_object(id, land(&mut bk, 0, 64), &mut bk).unwrap();
    let back = edited.with_object(id, map.object(id).unwrap().content().clone(), &mut bk).unwrap();
    let gens = [old, edited.object(id).unwrap().generation(), back.object(id).unwrap().generation()];
    assert!(gens.windows(2).all(|w| w[0] < w[1]), "every edit gives a new generation, undo content included: {gens:?}");
    assert_eq!(map.object(id).unwrap().generation(), old, "the old version keeps its generation");

    let loaded: LoadedMap = serde_json::from_slice(&serde_json::to_vec(&back).unwrap()).unwrap();
    let reloaded = loaded.into_map(&mut bk).unwrap();
    assert!(reloaded.object(id).unwrap().generation() > gens[2], "reading assigns fresh generations");
}

#[test]
fn independent_generation_sources_never_issue_the_same_generation() {
    // A clone of the bookkeeping and a fresh one count from where they start, yet each is a
    // source of its own: no generation of one equals a generation of another.
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let id = map.objects().iter().next().unwrap().id();
    let mut clone = bk.clone();
    // Fresh generations, with ids past the map's.
    let mut fresh = Bookkeeping { ids: bk.ids.clone(), generations: Generations::default() };
    let a = map.with_object(id, land(&mut bk, 0, 64), &mut bk).unwrap().object(id).unwrap().generation();
    let b = map.with_object(id, land(&mut clone, 0, 128), &mut clone).unwrap().object(id).unwrap().generation();
    let c = map.with_object(id, land(&mut fresh, 0, 256), &mut fresh).unwrap().object(id).unwrap().generation();
    assert_eq!(a.get(), b.get(), "the clone continues the same count");
    assert!(a != b && b != c && a != c, "but under a session of its own: {a:?} {b:?} {c:?}");
}

#[test]
fn ids_are_never_handed_out_again_after_reading() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let loaded: LoadedMap = serde_json::from_slice(&serde_json::to_vec(&map).unwrap()).unwrap();
    let mut fresh = Bookkeeping::default();
    let map = loaded.into_map(&mut fresh).unwrap();
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, land(&mut fresh, 0, 64), &mut fresh).unwrap();
    assert_eq!(map.objects().iter().filter(|o| o.id() == id).count(), 1);
    assert!(map.layers().iter().flat_map(|c| &c.nodes).all(|n| n.id.0 != id) && map.paper().unwrap().id != id);
}

#[test]
fn ids_inside_payloads_are_never_handed_out_again() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    // A new stack for the first object: its entry id is now the highest id the map uses.
    let first = map.objects().iter().next().unwrap().id();
    let map = map.with_object(first, land(&mut bk, 0, 64), &mut bk).unwrap();
    let nested: Vec<ObjectId> = map.object(first).unwrap().payload().nested_ids().collect();
    let top = map.layers().iter().flat_map(|c| &c.nodes).map(|n| n.id.0).chain(map.objects().iter().map(|o| o.id())).max().unwrap();
    assert!(nested.iter().all(|&n| n > top));

    let loaded: LoadedMap = serde_json::from_slice(&serde_json::to_vec(&map).unwrap()).unwrap();
    let mut fresh = Bookkeeping::default();
    let map = loaded.into_map(&mut fresh).unwrap();
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, land(&mut fresh, 0, 64), &mut fresh).unwrap();
    assert!(!nested.contains(&id), "an object id is not an id inside another object");
    let added: Vec<ObjectId> = map.object(id).unwrap().payload().nested_ids().collect();
    assert!(added.iter().all(|a| !nested.contains(a)), "nor are the ids inside a new one");

    // Content that brings in an id the map already uses is refused.
    let reused = map.object(first).unwrap().content().clone();
    assert!(matches!(map.with_new_object(CoreKind::WorldWater, None, reused.clone(), &mut fresh), Err(DocError::DuplicateId { .. })));
    assert!(matches!(map.with_object(id, reused, &mut fresh), Err(DocError::DuplicateId { .. })));
}

#[test]
fn locks_refuse_edits_but_not_paper_properties() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let id = map.objects().iter().next().unwrap().id();

    let locked = map.with_locked(LayerTarget::Core(CoreKind::WorldLand), true).unwrap();
    assert!(matches!(locked.with_new_object(CoreKind::WorldLand, None, land(&mut bk, 0, 64), &mut bk), Err(DocError::Locked { .. })));
    assert!(matches!(locked.with_object(id, land(&mut bk, 0, 64), &mut bk), Err(DocError::Locked { .. })));
    assert!(matches!(locked.without_object(id), Err(DocError::Locked { .. })));

    // A lock on a group holds for the layers inside it.
    let (grouped, group) = map.with_new_node(CoreKind::WorldWater, None, "Seas", true, &mut bk).unwrap();
    let (grouped, layer) = grouped.with_new_node(CoreKind::WorldWater, Some(group), "Bays", false, &mut bk).unwrap();
    let grouped = grouped.with_locked(LayerTarget::Node(group), true).unwrap();
    assert!(matches!(grouped.with_new_object(CoreKind::WorldWater, Some(layer), land(&mut bk, 0, 64), &mut bk), Err(DocError::Locked { .. })));

    // Nor can layers or groups be added inside a locked core layer or group.
    assert!(matches!(locked.with_new_node(CoreKind::WorldLand, None, "Isles", false, &mut bk), Err(DocError::Locked { .. })));
    assert!(matches!(grouped.with_new_node(CoreKind::WorldWater, Some(group), "Coves", false, &mut bk), Err(DocError::Locked { .. })));
    assert!(grouped.with_new_node(CoreKind::WorldWater, None, "Lakes", false, &mut bk).is_ok(), "outside the locked group");

    // The paper layer is locked by default (D19): painting on it is refused, its properties not.
    let marks = |c: ObjectContent| match c.payload {
        Payload::Painted { painted, .. } => ObjectContent { payload: Payload::Painted { kind: PaintedKind::MarkGroup, painted }, ..c },
        other => ObjectContent { payload: other, ..c },
    };
    assert!(matches!(map.with_new_object(CoreKind::WorldPaper, None, marks(land(&mut bk, 0, 64)), &mut bk), Err(DocError::Locked { .. })));
    assert!(map.with_paper(Some(paper(&mut bk))).is_ok());

    // A locked object refuses every edit but unlocking.
    let content = map.object(id).unwrap().content().clone();
    let frozen = map.with_object(id, ObjectContent { locked: true, ..content.clone() }, &mut bk).unwrap();
    assert!(matches!(frozen.with_object(id, land(&mut bk, 0, 64), &mut bk), Err(DocError::Locked { .. })));
    assert!(matches!(frozen.without_object(id), Err(DocError::Locked { .. })));
    assert!(frozen.with_object(id, content, &mut bk).is_ok());
}

#[test]
fn battle_maps_have_no_paper() {
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::Battle, &mut bk);
    assert_eq!(map.with_paper(Some(paper(&mut bk))).err(), Some(DocError::NoPaperHere));
}

#[test]
fn a_node_walk_stops_when_told_and_measures_only_what_is_asked() {
    let mut bk = Bookkeeping::default();
    let mut map = world(&mut bk);
    for x in 0..8 {
        map = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, x * 4096, 1024), &mut bk).unwrap().0;
    }
    let mut all = 0;
    assert!(map.visit_nodes(&mut |_| {
        all += 1;
        fantasymapcraft_doc::memory::Visit::Descend
    }));
    // Told to stop at the k-th node, the walk makes no further call, wherever k falls (inside a
    // chunk's objects too).
    for k in 1..all {
        let mut calls = 0;
        let finished = map.visit_nodes(&mut |_| {
            calls += 1;
            if calls == k { fantasymapcraft_doc::memory::Visit::Stop } else { fantasymapcraft_doc::memory::Visit::Descend }
        });
        assert!(!finished && calls == k, "stopped at {k}, called {calls} times");
    }
}

/// A painted object of `islands` small triangles, every edge owned by one fill; island `moved` (if
/// any) with one vertex moved. Made with `Outline::new_sharing` from `like`.
fn archipelago(islands: usize, moved: Option<usize>, like: Option<&fantasymapcraft_brush_model::Outline>, entry: ObjectId) -> ObjectContent {
    use fantasymapcraft_base::{Limits, Seed};
    use fantasymapcraft_brush_model::outline::OwnerInterval;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let limits = Limits::default();
    let triangle = |k: usize| {
        let (x, y) = ((k % 64) as i64 * 16_384 - (1 << 19), (k / 64) as i64 * 16_384 - (1 << 19));
        let tip = if moved == Some(k) { 9_000 } else { 8_192 };
        Polygon::new(Ring::new([GridPoint::new(x, y), GridPoint::new(x + 8_192, y), GridPoint::new(x, y + tip)], &limits).unwrap(), [])
    };
    let region = MultiPolygon::new((0..islands).map(triangle));
    let owned = |p: &GridPoint| OwnerSpan { from: *p, interval: OwnerInterval { owner: Owner::Entry(entry), segment: 0, t: [0.0, 1.0] } };
    let spans: Vec<Vec<OwnerSpan>> = region.rings().map(|r| r.points().iter().map(owned).collect()).collect();
    let outline = match like {
        Some(like) => Outline::new_sharing(region, spans, like).unwrap(),
        None => Outline::new(region, spans).unwrap(),
    };
    let body = MultiPolygon::new([triangle(0)]);
    let fill =
        PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    ObjectContent::new(
        "Islands",
        Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline } },
    )
}

/// The most nodes a walk over `edits` successive versions of an outline of `islands` islands, each
/// moving one island, visits for one version beyond the nodes the versions before it held: a
/// visitor that skips what it has seen, as the memory ledger's does. Every version is kept, as
/// history keeps them, so no node's address is given to another.
fn visits_per_edit(islands: usize, edits: usize) -> usize {
    use fantasymapcraft_doc::memory::Visit;
    let mut bk = Bookkeeping::default();
    let entry = bk.ids.allocate().unwrap();
    let (mut map, id) = new_map(MapKind::World, &mut bk).with_new_object(CoreKind::WorldLand, None, archipelago(islands, None, None, entry), &mut bk).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut walk = |m: &fantasymapcraft_doc::Map| {
        let mut visits = 0;
        m.visit_nodes(&mut |n| {
            visits += 1;
            if seen.insert(n.addr) { Visit::Descend } else { Visit::Skip }
        });
        visits
    };
    walk(&map);
    let mut versions = Vec::new();
    let mut most = 0;
    for k in 0..edits {
        let Payload::Painted { painted, .. } = map.object(id).unwrap().payload() else { unreachable!() };
        let content = archipelago(islands, Some(k * 7 % islands), Some(&painted.outline), entry);
        let next = map.with_object(id, content, &mut bk).unwrap();
        most = most.max(walk(&next));
        versions.push(std::mem::replace(&mut map, next));
    }
    most
}

/// Fix round 1 (#145): a walk that skips what it has seen reads, for each new version of an outline
/// of many islands where one island moved, about as many nodes with 4,000 islands as with 1,000:
/// what changed and the paths above it, not a pointer per island (which, over a history of small
/// edits, would run past the ledger's visit budget while the bytes still fit).
#[test]
fn the_walk_of_a_small_edit_does_not_grow_with_the_islands_it_left() {
    let (few, many) = (visits_per_edit(1_000, 20), visits_per_edit(4_000, 20));
    assert!(many as f64 <= 1.25 * few as f64 + 64.0, "{many} visits per edit with 4,000 islands against {few} with 1,000");
}

/// Content that owns no id (a placed symbol) takes the quick check of its new id (R5 SC4), which
/// refuses an id the map uses as an object's, a layer's or inside a payload, as the full one does:
/// an allocator left behind the map never hands one out again.
#[test]
fn an_object_owning_no_id_is_never_given_one_the_map_uses() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let first = map.objects().iter().next().unwrap().id();
    let map = map.with_object(first, land(&mut bk, 0, 64), &mut bk).unwrap();
    let used: std::collections::BTreeSet<u64> = map
        .layers()
        .iter()
        .flat_map(|c| c.nodes.iter().map(|n| n.id.0.raw()))
        .chain(map.objects().iter().flat_map(|o| std::iter::once(o.id()).chain(o.payload().nested_ids())).map(|id| id.raw()))
        .chain(map.paper().map(|p| p.id.raw()))
        .collect();
    // An allocator that starts at 1 again walks through every id the map uses.
    let mut behind = Bookkeeping::default();
    let (mut map, mut refused) = (map, std::collections::BTreeSet::new());
    let top = used.iter().copied().max().unwrap();
    while behind.ids.floor() <= top {
        match map.with_new_object(CoreKind::WorldTerrain, None, crate::instance(0, None), &mut behind) {
            Ok((next, id)) => {
                assert!(!used.contains(&id.raw()), "id {id} was handed out again");
                map = next;
            }
            Err(DocError::DuplicateId { id }) => drop(refused.insert(id.raw())),
            Err(e) => panic!("{e:?}"),
        }
    }
    assert_eq!(refused, used, "every id in use is refused, those inside payloads included");
}

#[test]
fn a_junction_id_named_after_its_object_is_gone_is_never_handed_out_again() {
    use fantasymapcraft_doc::LineEnd;
    let mut bk = Bookkeeping::default();
    let (map, j, end, _) = crate::crossroads(&mut bk);
    // Inside a transaction a junction may go before the steps that name it are dropped: its id
    // still counts towards the ids the allocator must be past.
    let (more, last) = map.with_new_object(CoreKind::WorldPlaces, None, crate::junction(8192, 8192), &mut bk).unwrap();
    let named = more.with_object(end, crate::route(&[(-8192, 0), (0, 0)], &[(1, last)]), &mut bk).unwrap().without_object(last).unwrap();
    assert!(named.max_id().is_some_and(|m| m >= last), "the reference to the deleted junction counts");
    assert!(named.objects().iter().all(|o| o.id() != last));
    // A line's end joining an object that is gone counts too, and a map naming one reads (it is a
    // loose reference, not the network's): reading raises the allocator past it.
    let mut floor = Bookkeeping::default();
    floor.ids.raise_floor(bk.ids.floor() + 100);
    let gone = floor.ids.allocate().unwrap();
    let mut c = map.object(end).unwrap().content().clone();
    if let Payload::Line(l) = &mut c.payload {
        l.ends[0] = LineEnd::Joins(gone);
    }
    let loose = map.with_object(end, c, &mut bk).unwrap();
    assert_eq!(loose.check_network(), Ok(()));
    assert_eq!(loose.max_id(), Some(gone));
    let loaded: LoadedMap = serde_json::from_slice(&serde_json::to_vec(&loose).unwrap()).unwrap();
    let mut fresh = Bookkeeping::default();
    let reread = loaded.into_map(&mut fresh).unwrap();
    let (_, id) = reread.with_new_object(CoreKind::WorldPlaces, None, crate::junction(0, 4096), &mut fresh).unwrap();
    assert!(id > gone && id != j, "an id a line names is not handed out again");
}

/// #194: many objects inserted together give what inserting them one by one gives (ids, order,
/// content, refusals; fresh generations), in work that grows with the map's size and theirs together,
/// not with their product.
#[test]
fn objects_inserted_together_are_those_inserted_one_by_one_in_near_linear_work() {
    type Batch = Box<dyn Fn(&mut Bookkeeping) -> Vec<ObjectContent>>;
    let one_by_one = |map: &fantasymapcraft_doc::Map, core, contents: Vec<ObjectContent>, bk: &mut Bookkeeping| {
        let (mut map, mut ids) = (map.clone(), Vec::new());
        for c in contents {
            let (next, id) = map.with_new_object(core, None, c, bk)?;
            (map, ids) = (next, [ids, vec![id]].concat());
        }
        Ok::<_, DocError>((map, ids))
    };
    let same = |core, base: &dyn Fn(&mut Bookkeeping) -> fantasymapcraft_doc::Map, batch: Batch| {
        let mut bk = Bookkeeping::default();
        let map = base(&mut bk);
        let contents = batch(&mut bk);
        let mut alone = bk.clone();
        let together = map.with_new_objects_counting(core, None, contents.clone(), &mut bk);
        let each = one_by_one(&map, core, contents, &mut alone);
        match (together, each) {
            (Ok((a, ids, work)), Ok((b, each_ids))) => {
                assert_eq!(ids, each_ids);
                assert_eq!((a.semantic_hash(), a.layers()), (b.semantic_hash(), b.layers()));
                let generations: std::collections::BTreeSet<_> = a.objects().iter().map(|o| o.generation()).collect();
                assert_eq!(generations.len(), a.objects().len(), "each new object has a fresh generation");
                // A clone of the bookkeeping is a new source that continues the count, so each
                // object's count is one by one's.
                assert!(a.objects().iter().all(|o| b.object(o.id()).unwrap().generation().get() == o.generation().get()), "the same generation counts");
                Some(work)
            }
            (Err(a), Err(b)) => {
                assert_eq!(a, b);
                None
            }
            (a, b) => panic!("together {:?}, one by one {:?}", a.map(|r| r.1), b.map(|r| r.1)),
        }
    };
    let filled = |n: usize| {
        move |bk: &mut Bookkeeping| {
            let map = world(bk);
            map.with_new_objects(CoreKind::WorldTerrain, None, (0..n).map(|i| crate::instance(i as i64, None)).collect(), bk).unwrap().0
        }
    };
    // Content that owns ids (painted land), and a batch whose last item owns the ids an earlier one does.
    assert!(same(CoreKind::WorldLand, &world, Box::new(|bk| (0..3).map(|i| land(bk, i * 4096, 512)).collect())).is_some());
    let dup: Batch = Box::new(|bk| {
        let twice = land(bk, 0, 512);
        vec![twice.clone(), land(bk, 8192, 512), twice]
    });
    assert!(same(CoreKind::WorldLand, &world, dup).is_none(), "refused as one by one");
    // A batch whose second item owns the id the first is about to be given.
    let taken: Batch = Box::new(|bk| {
        let first = land(bk, 0, 512);
        // Its ids start at the one the first item is given next.
        let second = land(&mut bk.clone(), 8192, 512);
        vec![first, second]
    });
    assert!(same(CoreKind::WorldLand, &world, taken).is_none(), "an id a later item owns is refused as one by one");
    let work = |n: usize| same(CoreKind::WorldTerrain, &filled(n), Box::new(move |_| (0..n).map(|i| crate::instance(3 * i as i64, None)).collect())).unwrap();
    let (small, large) = (work(1_000), work(2_000));
    assert!(large <= small * 5 / 2, "twice the map and twice the objects cost at most about twice the work: {small} → {large}");
}

/// What a map unit measures holds the user's text: it is counted, once, however many versions
/// after it keep it.
#[test]
fn a_maps_distance_is_counted_once_for_the_versions_that_share_it() {
    use fantasymapcraft_doc::{Map, MapDistance, MapSettings, memory::Visit};
    let map = new_map(MapKind::World, &mut Bookkeeping::default());
    let distance = std::sync::Arc::new(MapDistance { unit: "leagues".repeat(3), per_mu: 0.5 });
    let a = map.with_settings(MapSettings { distance: Some(distance), ..map.settings().clone() }).unwrap();
    let b = a.with_settings(MapSettings { map_scale: Some(2.0), ..a.settings().clone() }).unwrap();
    let held = |maps: &[&Map]| {
        let mut nodes = std::collections::BTreeMap::new();
        for map in maps {
            map.visit_nodes(&mut |n| {
                nodes.insert(n.addr, n.bytes());
                Visit::Descend
            });
        }
        nodes.values().sum::<u64>()
    };
    assert!(held(&[&a]) >= held(&[&map]) + 21, "its text is counted");
    assert_eq!(held(&[&a, &b]), held(&[&a]), "once for both");
}

/// The outlines a map gives its text styles are counted, their list and the styles' names, in every version that has its own.
#[test]
fn a_maps_outlines_are_counted() {
    use fantasymapcraft_doc::{LookOverrides, Map, MapLook, RefId, memory::Visit};
    let map = new_map(MapKind::World, &mut Bookkeeping::default());
    let style = RefId::new(format!("names.{}", "long".repeat(10))).unwrap();
    let outlined = |map: &Map, width| {
        let overrides = LookOverrides::default().with_outline(&style, Some(width), None).unwrap();
        map.with_look(MapLook { overrides, ..map.look().clone() }, map.packs().to_vec()).unwrap()
    };
    let held = |maps: &[&Map]| {
        let mut nodes = std::collections::BTreeMap::new();
        for map in maps {
            map.visit_nodes(&mut |n| {
                nodes.insert(n.addr, n.bytes());
                Visit::Descend
            });
        }
        nodes.values().sum::<u64>()
    };
    let (a, b) = (outlined(&map, 40), outlined(&map, 80));
    let own = held(&[&a]) - held(&[&map]);
    assert!(own >= (style.as_str().len() + size_of::<fantasymapcraft_doc::StyleOutline>()) as u64, "{own}");
    assert!(held(&[&a, &b]) >= held(&[&a]) + own, "each version's own");
}

#[test]
fn generation_output_ids_are_reserved_even_after_the_output_is_gone() {
    let mut bk = Bookkeeping::default();
    let historical = ObjectId::from_raw(9000).unwrap();
    let map = world(&mut bk).with_records(vec![crate::record(vec![historical])]).unwrap();
    assert!(map.max_id().unwrap() >= historical);
    let loaded: LoadedMap = serde_json::from_slice(&serde_json::to_vec(&map).unwrap()).unwrap();
    let mut fresh = Bookkeeping::default();
    loaded.into_map(&mut fresh).unwrap();
    assert!(fresh.ids.allocate().unwrap() > historical);
}
