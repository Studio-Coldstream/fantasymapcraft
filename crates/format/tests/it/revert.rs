//! The patches between two versions (undo and redo): for every pair of versions a session could
//! hold, they turn one into the other exactly, through `doc`'s checked edits and the codec.

use fantasymapcraft_base::{Limits, MapId, Seed};
use fantasymapcraft_doc::{
    Bookkeeping, CellGrid, CoreKind, LayerNode, LayerTarget, LookGroup, LookOverrides, Map, MapKind, MapLook, MapMeta, NodeKind, ObjectContent, PackItemRef,
    PackRef, RefId, RoleColour, StyleOverrides,
};
use fantasymapcraft_format::{Build, FormatError, Patch, diff, diff_counting, restore_patches};
use fantasymapcraft_geom::{CellSize, GridPoint, GridRect};

use crate::land;
use crate::patch::edits;

/// The versions of [`edits`], then objects stacked three high with the middle one removed, an
/// object locked, and locked layers: what undo must put back in place, past the locks.
fn versions() -> Vec<Map> {
    let mut bk = Bookkeeping::default();
    let mut out: Vec<Map> = edits(&mut bk).into_iter().map(|(m, _)| m).collect();
    let mut map = out.last().unwrap().clone();
    let mut ids = Vec::new();
    for x in [20_000, 40_000, 60_000] {
        let (next, id) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, x, 512), &mut bk).unwrap();
        map = next;
        ids.push(id);
    }
    out.push(map.clone());
    let map = map.without_object(ids[1]).unwrap();
    out.push(map.clone());
    let locked = ObjectContent { locked: true, ..map.object(ids[2]).unwrap().content().clone() };
    let map = map.with_object(ids[2], locked, &mut bk).unwrap();
    out.push(map.clone());
    let map = map.with_locked(LayerTarget::Core(CoreKind::WorldLand), true).unwrap();
    let bays = map.layer(CoreKind::WorldWater).unwrap().nodes.iter().find(|n| n.name == "Bays").unwrap().id;
    let map = map.with_locked(LayerTarget::Node(bays), true).unwrap();
    out.push(map.clone());
    // A group holding a half-opaque layer with an object (a layer that comes back comes back
    // opaque, then takes its opacity), then the same group rebuilt under its id with what it
    // holds, renamed and the layer opaque again (a group kept and renamed keeps its nodes).
    let (map, reefs) = map.with_new_node(CoreKind::WorldWater, None, "Reefs", true, &mut bk).unwrap();
    let (map, atolls) = map.with_new_node(CoreKind::WorldWater, Some(reefs), "Atolls", false, &mut bk).unwrap();
    let map = map.with_node_opacity(atolls, 30).unwrap();
    let content = land(&mut bk, 80_000, 256);
    let (map, atoll) = map.with_new_object(CoreKind::WorldWater, Some(atolls), content.clone(), &mut bk).unwrap();
    out.push(map.clone());
    let nodes = &map.layer(CoreKind::WorldWater).unwrap().nodes;
    let (gi, li) = (nodes.iter().position(|n| n.id == reefs).unwrap(), nodes.iter().position(|n| n.id == atolls).unwrap());
    let map = map.without_object(atoll).unwrap().without_node(atolls).unwrap().without_node(reefs).unwrap();
    let mut group = LayerNode::layer(reefs, None, "Shoals");
    group.kind = NodeKind::Group;
    let map = map.with_node_restored(CoreKind::WorldWater, gi, group).unwrap();
    let map = map.with_node_restored(CoreKind::WorldWater, li, LayerNode::layer(atolls, Some(reefs), "Atolls")).unwrap();
    let map = map.with_object_restored(atolls, 0, atoll, content, &mut bk).unwrap();
    out.push(map.clone());
    // Only a name and opacity changed, then the group locked: undoing it renames under that lock,
    // so the lock comes off first (a lock refuses a rename like any edit, D54).
    let map = map.with_node_renamed(atolls, "Lagoons").unwrap().with_node_opacity(atolls, 70).unwrap();
    let map = map.with_locked(LayerTarget::Node(reefs), true).unwrap();
    out.push(map.clone());
    // A generation: an object made with its record, as one step (R5 WG2); undoing it takes both.
    let map = map.with_locked(LayerTarget::Core(CoreKind::WorldLand), false).unwrap();
    let (map, made) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, 100_000, 512), &mut bk).unwrap();
    let mut records = map.records().to_vec();
    records.push(fantasymapcraft_doc::GenerationRecord {
        recipe: fantasymapcraft_doc::RefId::new("worldgen.land").unwrap(),
        recipe_version: 2,
        seed: fantasymapcraft_base::Seed(3),
        params: Vec::new(),
        packs: Vec::new(),
        outputs: vec![made],
    });
    let map = map.with_records(records).unwrap();
    out.push(map.clone());
    // R4 K1: a partial look (colours from another pack's look, with map overrides) and its pack;
    // then one look for every group; a land's style overrides; then changed with it locked.
    let map = map.with_look(partial_look(), look_packs()).unwrap();
    out.push(map.clone());
    let map = map.with_look(MapLook::uniform(item("other-kit", "sepia")), look_packs()).unwrap();
    out.push(map.clone());
    let styled = ObjectContent { style: style([10, 20, 30, 255]), ..map.object(made).unwrap().content().clone() };
    let map = map.with_object(made, styled.clone(), &mut bk).unwrap();
    out.push(map.clone());
    let map = map.with_object(made, ObjectContent { style: style([40, 50, 60, 255]), locked: true, ..styled }, &mut bk).unwrap();
    out.push(map.clone());
    // R5 RI: a reference picture, its place changed, then another picture.
    let mut other = crate::reference();
    let map = map.with_reference(Some(other.clone())).unwrap();
    out.push(map.clone());
    let place = fantasymapcraft_doc::ReferencePlace { opacity: 80, locked: true, ..other.place };
    out.push(map.with_reference_place(place).unwrap());
    other.name = "other.png".into();
    out.push(map.with_reference(Some(other)).unwrap());
    out
}

/// Fading or moving the reference picture, and undoing that, writes its place and never its file
/// again; another picture is written whole.
#[test]
fn a_reference_pictures_place_is_patched_without_its_file() {
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk).with_reference(Some(crate::reference())).unwrap();
    let place = fantasymapcraft_doc::ReferencePlace { opacity: 10, ..crate::reference().place };
    let faded = map.with_reference_place(place).unwrap();
    for (from, to) in [(&map, &faded), (&faded, &map)] {
        let patches = diff(from, to).unwrap();
        assert!(matches!(patches.as_slice(), [Patch::ReferencePlace { .. }]));
        assert!(patches[0].encode(Build::Development).unwrap().len() < crate::reference().file.bytes().len());
    }
    let bare = map.with_reference(None).unwrap();
    assert!(matches!(diff(&bare, &map).unwrap().as_slice(), [Patch::Reference { picture: Some(_) }]));
}

fn item(pack: &str, look: &str) -> PackItemRef {
    PackItemRef { pack: RefId::new(pack).unwrap(), id: RefId::new(look).unwrap() }
}

/// The packs [`partial_look`] names.
fn look_packs() -> Vec<PackRef> {
    ["core", "other-kit"].map(|id| PackRef { id: RefId::new(id).unwrap(), version: 2, content_hash: [5; 32], name: None }).to_vec()
}

/// Colours from `other-kit`'s sepia, every other group `core`'s inked, with a map colour.
fn partial_look() -> MapLook {
    let colour = RoleColour { role: RefId::new("ink").unwrap(), rgba: [1, 2, 3, 255] };
    let look = MapLook::uniform(item("core", "inked")).with_group(LookGroup::Colours, Some(item("other-kit", "sepia")));
    MapLook { overrides: LookOverrides { colours: vec![colour], grid_opacity: Some(60), outlines: Vec::new() }, ..look }
}

fn style(rgba: [u8; 4]) -> StyleOverrides {
    StyleOverrides { colours: vec![RoleColour { role: RefId::new("ink").unwrap(), rgba }] }
}

#[test]
fn the_patches_between_any_two_versions_give_the_target_exactly() {
    let versions = versions();
    for (i, from) in versions.iter().enumerate() {
        for (j, to) in versions.iter().enumerate() {
            let patches = diff(from, to).unwrap_or_else(|e| panic!("{i} → {j}: {e:?}"));
            assert_eq!(patches.is_empty(), from.semantic_hash() == to.semantic_hash(), "{i} → {j}: patches only for a change");
            let mut bk = Bookkeeping::default();
            let mut map = from.clone();
            for p in &patches {
                let decoded = Patch::decode(&p.encode(Build::Development).unwrap(), Build::Development).unwrap();
                assert_eq!(&decoded, p, "{i} → {j}: the patch round-trips");
                map = decoded.apply(Some(&map), &mut bk).unwrap_or_else(|e| panic!("{i} → {j}: {p:?} refused: {e:?}"));
            }
            assert_eq!(map.semantic_hash(), to.semantic_hash(), "{i} → {j}");
        }
    }
}

/// What a deletion's undo writes, computed from the map alone (PR #198's review: a deletion is
/// refused before it is staged when its undo would not fit), is exactly what the undo's [`diff`]
/// gives: for every version, each object that can be deleted alone, and all of them together,
/// past locked cores and nodes.
#[test]
fn restoring_deleted_objects_is_the_diff_back_from_the_map_without_them() {
    let (mut compared, mut past_locks) = (0, 0);
    for (v, map) in versions().iter().enumerate() {
        let ids: Vec<_> =
            map.layers().iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects().iter().copied()).filter(|&id| map.without_object(id).is_ok()).collect();
        let mut sets: Vec<std::collections::BTreeSet<_>> = ids.iter().map(|&id| [id].into()).collect();
        sets.push(ids.iter().copied().collect());
        for set in sets.into_iter().filter(|s| !s.is_empty()) {
            let without = set.iter().try_fold(map.clone(), |m, &id| m.without_object(id)).unwrap();
            let patches = restore_patches(map, &set).unwrap();
            assert_eq!(patches, diff(&without, map).unwrap(), "version {v}, {set:?}");
            compared += 1;
            past_locks += usize::from(patches.iter().any(|p| matches!(p, Patch::Locked { target: fantasymapcraft_format::Target::Node(_), .. })));
        }
    }
    assert!(compared > 10 && past_locks > 0, "{compared} compared, {past_locks} past a locked node");
}

/// R4 K1: a change of look (a look was refused here, as one no patch expressed, until K1; the
/// meta's fields still are, in [`identity_size_and_seed_changes_are_still_refused`]) is one
/// [`Patch::Look`] of the target's look and packs, whole: undoing a partial apply puts back every
/// group as it was, none implied by another; an object's style overrides alone are one
/// [`Patch::ObjectStyle`], its payload not written.
#[test]
fn a_look_change_is_one_look_patch_of_the_whole_look_and_a_restyle_writes_no_payload() {
    let versions = versions();
    // Found by what they hold, not where they are in the list.
    let styled_objects = |m: &Map| m.objects().iter().filter(|o| !o.content().style.is_empty()).count();
    let find = |what: &str, f: &dyn Fn(&Map) -> bool| versions.iter().find(|m| f(m)).unwrap_or_else(|| panic!("no version {what}"));
    let partial = find("with a partial look", &|m| m.look().uniform_look().is_none() && !m.look().is_default());
    let plain = &partial.with_look(MapLook::default(), Vec::new()).unwrap();
    let uniform = find("with one look and no style", &|m| m.look().uniform_look().is_some() && styled_objects(m) == 0);
    let styled = find("with one look and an unlocked styled land", &|m| {
        m.look().uniform_look().is_some() && m.objects().iter().any(|o| !o.content().style.is_empty() && !o.locked())
    });
    for (from, to) in [(plain, partial), (partial, plain), (partial, uniform), (uniform, partial)] {
        let patches = diff(from, to).unwrap();
        assert_eq!(patches, [Patch::Look { look: to.look().clone(), packs: to.packs().to_vec() }]);
    }
    assert_ne!(partial.look().group(LookGroup::Colours), partial.look().group(LookGroup::Text), "the partial look keeps its groups apart");
    for (from, to) in [(uniform, styled), (styled, uniform)] {
        let patches = diff(from, to).unwrap();
        assert!(patches.iter().any(|p| matches!(p, Patch::ObjectStyle { .. })), "{patches:?}");
        assert!(!patches.iter().any(|p| matches!(p, Patch::ObjectReplace { .. } | Patch::ObjectRestore { .. })), "{patches:?}");
    }
}

/// R5 V3b (C10): a title change is one [`Patch::MapTitle`] holding the target's title exactly, as
/// stored: empty, only spaces, or with spaces around it, never trimmed. Between every pair of
/// versions, with or without other changes beside it, undo and redo give the target's meta
/// exactly, and its content.
#[test]
fn a_title_change_reverts_exactly_even_to_an_empty_or_spaced_title() {
    let versions = versions();
    let titles = ["Untitled", "", " ", "  Spaced  ", "\tTabbed\n", "Ünïcödé ✓"];
    let maps: Vec<Map> = [&versions[3], versions.last().unwrap()].iter().flat_map(|m| titles.map(|t| m.with_title(t).unwrap())).collect();
    let mut emptied = false;
    for (i, from) in maps.iter().enumerate() {
        for (j, to) in maps.iter().enumerate() {
            let patches = diff(from, to).unwrap_or_else(|e| panic!("{i} → {j}: {e:?}"));
            let titled: Vec<Patch> = patches.iter().filter(|p| matches!(p, Patch::MapTitle { .. })).cloned().collect();
            let retitled = from.meta().title != to.meta().title;
            assert_eq!(titled, if retitled { vec![Patch::MapTitle { title: to.meta().title.clone() }] } else { vec![] }, "{i} → {j}");
            if retitled && from.semantic_hash() != to.with_title(from.meta().title.clone()).unwrap().semantic_hash() {
                assert!(patches.len() > 1, "{i} → {j}: the title beside the other changes");
            } else if retitled {
                assert_eq!(patches.len(), 1, "{i} → {j}: only the title changed, so only the title is written");
            }
            let mut bk = Bookkeeping::default();
            let mut map = from.clone();
            for p in &patches {
                let decoded = Patch::decode(&p.encode(Build::Development).unwrap(), Build::Development).unwrap();
                assert_eq!(&decoded, p, "{i} → {j}: the patch round-trips");
                map = decoded.apply(Some(&map), &mut bk).unwrap_or_else(|e| panic!("{i} → {j}: {p:?} refused: {e:?}"));
            }
            assert_eq!(map.meta(), to.meta(), "{i} → {j}: the target's title, exactly");
            assert_eq!(map.semantic_hash(), to.semantic_hash(), "{i} → {j}");
            emptied |= retitled && to.meta().title.trim().is_empty();
        }
    }
    assert!(emptied, "reverted to an empty or spaced title");
}

/// R5 V3b (C10): the title is the only field of the map's meta a patch changes. Two maps that differ
/// in any other field (identity, kind, size, seed, grid, smallest feature, limits), alone or beside
/// a title change, are refused both ways.
#[test]
fn identity_size_and_seed_changes_are_still_refused() {
    let bk = Bookkeeping::default();
    let made = |meta: MapMeta| Map::new(meta, &mut bk.clone()).unwrap();
    let base = crate::meta(MapKind::World);
    let a = made(base.clone());
    assert!(diff(&a, &made(base.clone())).unwrap().is_empty(), "the same meta: nothing to write");
    let wider = GridRect::new(GridPoint::new(-1 << 19, -1 << 20), GridPoint::new(1 << 20, 1 << 20));
    let others = [
        MapMeta { id: MapId::from_bytes([8; 16]), ..base.clone() },
        MapMeta { kind: MapKind::City, ..base.clone() },
        MapMeta { extent: wider, ..base.clone() },
        MapMeta { seed: Seed(43), ..base.clone() },
        MapMeta { grid: Some(CellGrid::new(CellSize::new(10).unwrap())), ..base.clone() },
        MapMeta { min_feature_mu: 1.0, ..base.clone() },
        MapMeta { limits: Limits::default().with_max_extent_mu(2048).unwrap(), ..base.clone() },
    ];
    for other in others {
        let b = made(other);
        for b in [b.clone(), b.with_title("Elsewhere").unwrap()] {
            for (from, to) in [(&a, &b), (&b, &a)] {
                assert!(matches!(diff(from, to), Err(FormatError::NoPatch { .. })), "{:?} → {:?}", from.meta(), to.meta());
            }
        }
    }
}

/// A map whose land layer stacks `k` objects, and the same with the middle one removed.
fn stacked(k: i64) -> (Map, Map) {
    let mut bk = Bookkeeping::default();
    let mut map = crate::world(&mut bk);
    let mut ids = Vec::new();
    for i in 0..k {
        let (next, id) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, i * 2048, 512), &mut bk).unwrap();
        map = next;
        ids.push(id);
    }
    let removed = map.without_object(ids[ids.len() / 2]).unwrap();
    (map, removed)
}

#[test]
fn the_work_of_a_diff_grows_with_the_lists_it_looks_into_not_their_square() {
    let work = |k: i64| {
        let (full, removed) = stacked(k);
        // A flag change on a populated layer, and an object taken from the middle of it.
        let hidden = full.with_visible(LayerTarget::Core(CoreKind::WorldLand), false).unwrap();
        let (flag, flag_work) = diff_counting(&full, &hidden).unwrap();
        assert_eq!(flag.len(), 1, "a flag change is one patch");
        let (back, back_work) = diff_counting(&removed, &full).unwrap();
        // Only the one object comes back (around it, the paper layer's lock is lifted and set again).
        let objects: Vec<&Patch> = back.iter().filter(|p| !matches!(p, Patch::Locked { .. })).collect();
        assert!(matches!(objects.as_slice(), [Patch::ObjectRestore { .. }]), "{back:?}");
        (flag_work, back_work)
    };
    let (small, large) = (work(150), work(300));
    assert!(large.0 <= small.0 * 5 / 2 && large.1 <= small.1 * 5 / 2, "doubling the list at most doubles the work: {small:?} → {large:?}");
    // A shared layer tree is not looked into at all.
    let (full, _) = stacked(150);
    let mut settings = full.settings().clone();
    settings.clip_to_paper = !settings.clip_to_paper;
    let other = full.with_settings(settings).unwrap();
    assert!(diff_counting(&full, &other).unwrap().1 < 150, "the layer tree is shared");
}

#[test]
fn a_stroke_appended_to_a_deep_stack_records_no_more_than_one_on_a_shallow_stack() {
    let size = |depth: i64| {
        let mut bk = Bookkeeping::default();
        let map = crate::world(&mut bk);
        let (map, ink) = map.with_new_object(CoreKind::WorldLand, None, crate::marks(&mut bk, depth), &mut bk).unwrap();
        let mut grown = map.object(ink).unwrap().content().clone();
        let fantasymapcraft_doc::Payload::Painted { painted, .. } = &mut grown.payload else { unreachable!() };
        painted.entries.push(crate::ribbon(&mut bk, 90_000));
        let after = map.with_object(ink, grown, &mut bk).unwrap();
        let (redo, undo) = (diff(&map, &after).unwrap(), diff(&after, &map).unwrap());
        // (The world's locked core layer is unlocked around the edit.)
        let only_stack =
            |p: &[Patch]| p.iter().filter(|p| matches!(p, Patch::StackEdit { .. })).count() == 1 && !p.iter().any(|p| matches!(p, Patch::ObjectReplace { .. }));
        assert!(only_stack(&redo) && only_stack(&undo), "{redo:?} {undo:?}");
        let bytes = |p: &[Patch]| p.iter().map(|p| p.encode(Build::Development).unwrap().len()).sum::<usize>();
        (bytes(&redo), bytes(&undo))
    };
    let (shallow, deep) = (size(1), size(200));
    assert!(deep.0 <= shallow.0 + 8 && deep.1 <= shallow.1 + 8, "{shallow:?} {deep:?}");
}

/// An outline change that only flips the sign of a zero span parameter is a change: the two
/// outlines are unequal (their bytes differ), so the patch between the versions carries the new
/// content and replaying it gives its bytes, not the old ones (P1b-O4a fix round 1: `content_patch`
/// takes `==` for "the same bytes").
#[test]
fn a_zero_of_the_other_sign_in_an_outline_is_patched() {
    use fantasymapcraft_brush_model::{Outline, OwnerSpan};
    use fantasymapcraft_doc::Payload;
    let mut bk = Bookkeeping::default();
    let map = Map::new(crate::meta(fantasymapcraft_doc::MapKind::World), &mut bk).unwrap();
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, 0, 4096), &mut bk).unwrap();
    let mut content = map.object(id).unwrap().content().clone();
    let Payload::Painted { painted, .. } = &mut content.payload else { unreachable!() };
    let mut spans: Vec<Vec<OwnerSpan>> = painted.outline.to_spans();
    for s in spans.iter_mut().flatten() {
        s.interval.t[0] = -0.0;
    }
    let flipped = Outline::new(painted.outline.to_region(), spans).unwrap();
    assert!(flipped != painted.outline, "a −0 is not a +0");
    assert_ne!(serde_json::to_string(&flipped).unwrap(), serde_json::to_string(&painted.outline).unwrap());
    painted.outline = flipped.clone();
    let next = map.with_object(id, content, &mut bk).unwrap();
    let patches = diff(&map, &next).unwrap();
    // (Since P1b-D3b by what changed: the outline's chunks, here the whole small ring.)
    assert!(patches.iter().any(|p| matches!(p, Patch::PaintedEdit { .. })), "the outline's new bytes are written: {patches:?}");
    let mut session = bk.clone();
    let mut replayed = map.clone();
    for p in &patches {
        let p = Patch::decode(&p.encode(Build::Development).unwrap(), Build::Development).unwrap();
        replayed = p.apply(Some(&replayed), &mut session).unwrap();
    }
    let Payload::Painted { painted, .. } = replayed.object(id).unwrap().payload() else { unreachable!() };
    assert_eq!(serde_json::to_string(&painted.outline).unwrap(), serde_json::to_string(&flipped).unwrap());
}

/// Adding, replacing and undoing a border with its pack works through every checked patch,
/// including locked titles, groups and cores and a change of package.
#[test]
fn title_border_packs_precede_their_references_in_both_replay_directions() {
    use fantasymapcraft_doc::{Decoration, Payload, TitleBorder, TitleBox};
    let mut bk = Bookkeeping::default();
    let base = crate::world(&mut bk);
    let pack = |id: &str| PackRef { id: RefId::new(id).unwrap(), version: 1, content_hash: [4; 32], name: Some(id.into()) };
    let title = |pack: &str| {
        ObjectContent::new(
            "Title",
            Payload::Decoration(Decoration::Title(TitleBox {
                at: GridPoint::new(0, 0),
                text: "Marches".into(),
                subtitle: None,
                style: RefId::new("names.default").unwrap(),
                border: TitleBorder::Plain,
                drawn_as: Some(item(pack, "ruled")),
                size: None,
                weight: None,
                colour: None,
                outline: None,
                panel: None,
            })),
        )
    };
    let mut packs = base.packs().to_vec();
    packs.push(pack("test.first"));
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    let listed = base.with_look(base.look().clone(), packs).unwrap();
    let (first, id) = listed.with_new_object(CoreKind::WorldFinish, None, title("test.first"), &mut bk).unwrap();
    let cleared = first
        .with_object(
            id,
            ObjectContent {
                payload: match title("test.first").payload {
                    Payload::Decoration(Decoration::Title(mut t)) => {
                        t.drawn_as = None;
                        Payload::Decoration(Decoration::Title(t))
                    }
                    _ => unreachable!(),
                },
                ..title("test.first")
            },
            &mut bk,
        )
        .unwrap();
    let mut packs = base.packs().to_vec();
    packs.push(pack("test.second"));
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    let listed = cleared.with_look(base.look().clone(), packs).unwrap();
    let second = listed.with_object(id, title("test.second"), &mut bk).unwrap();
    let locked = second
        .with_object(id, ObjectContent { locked: true, ..title("test.second") }, &mut bk)
        .unwrap()
        .with_locked(LayerTarget::Core(CoreKind::WorldFinish), true)
        .unwrap();
    for from in [&base, &first, &second, &locked] {
        for to in [&base, &first, &second, &locked] {
            let mut map = from.clone();
            for patch in diff(from, to).unwrap() {
                let decoded = Patch::decode(&patch.encode(Build::Development).unwrap(), Build::Development).unwrap();
                map = decoded.apply(Some(&map), &mut bk).unwrap();
            }
            assert_eq!(map.semantic_hash(), to.semantic_hash());
            assert_eq!(serde_json::to_value(map).unwrap(), serde_json::to_value(to).unwrap());
        }
    }
}

/// Package replacement must not leave a temporarily dangling floor, wall, surface or ground.
#[test]
fn future_drawing_packages_replay_before_references_in_both_directions() {
    use fantasymapcraft_doc::{Payload, Surface, SurfaceKind};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    let mut bk = Bookkeeping::default();
    let base = Map::new(MapMeta { kind: MapKind::Battle, ..crate::meta(MapKind::Battle) }, &mut bk).unwrap();
    let mut versions = vec![base.clone()];
    for name in ["tests.first", "tests.second"] {
        let pack = PackRef { id: RefId::new(name).unwrap(), version: 1, content_hash: [4; 32], name: None };
        let listed = base.with_look(Default::default(), vec![pack]).unwrap();
        let mut settings = listed.settings().clone();
        settings.ground_drawn_as = Some(item(name, "ground.later"));
        let ground = listed.with_settings(settings).unwrap();
        versions.push(ground.clone()); // No object changes: settings still need staging.
        let mut plan = crate::spec::wall_plan();
        plan.walls[0].drawn_as = Some(item(name, "wall.later"));
        plan.rooms[0].drawn_as = Some(item(name, "floor.later"));
        let (map, _) = ground.with_new_object(CoreKind::BattleWalls, None, ObjectContent::new("Rooms", Payload::WallPlan(plan)), &mut bk).unwrap();
        let area = MultiPolygon::new([Polygon::new(
            Ring::new([GridPoint::new(0, 0), GridPoint::new(4096, 0), GridPoint::new(4096, 4096), GridPoint::new(0, 4096)], &Default::default()).unwrap(),
            [],
        )]);
        let surface = Surface { drawn_as: Some(item(name, "surface.later")), ..Surface::new(SurfaceKind::Dirt, area) };
        let (map, _) = map.with_new_object(CoreKind::BattleGround, None, ObjectContent::new("Surface", Payload::Surface(surface)), &mut bk).unwrap();
        versions.push(map.with_locked(LayerTarget::Core(CoreKind::BattleWalls), true).unwrap());
    }
    for from in &versions {
        for to in &versions {
            let mut map = from.clone();
            for patch in diff(from, to).unwrap() {
                let patch = Patch::decode(&patch.encode(Build::Development).unwrap(), Build::Development).unwrap();
                map = patch.apply(Some(&map), &mut bk).unwrap();
            }
            assert_eq!(map.semantic_hash(), to.semantic_hash());
            assert_eq!(serde_json::to_value(map).unwrap(), serde_json::to_value(to).unwrap());
        }
    }
}
