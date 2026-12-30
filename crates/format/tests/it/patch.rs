//! The patch codec: every P0c edit, encoded, decoded and applied on a fresh session, gives the
//! same content as the direct `doc` edit; ids the session has passed are refused.

use fantasymapcraft_base::Seed;
use fantasymapcraft_doc::{Bookkeeping, CoreKind, GenerationRecord, LayerId, LayerTarget, Map, MapKind, PaperSheet, RecipeParam, RefId};
use fantasymapcraft_format::parts::{Assembler, MAX_PARTED_BYTES, PART_HEADER, PART_MAGIC, Records, stored_len};
use fantasymapcraft_format::patch::{MAGIC, MAX_PATCH_BYTES, PATCH_VERSION};
use fantasymapcraft_format::{Build, FormatError, Patch, Target, bundle};
use fantasymapcraft_journal::MAX_PAYLOAD;

use crate::{coast, fill_area, instance, land, marks, meta, paper, ribbon};

#[test]
fn seeded_restores_and_removals_match_sequential_patches_even_on_refusal() {
    let mut seed = 0x5eed_u64;
    let mut next = |n| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize % n
    };
    for round in 0..120 {
        let mut bk = Bookkeeping::default();
        let map = crate::world(&mut bk);
        let layer = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
        let (map, ids) = map.with_new_objects(CoreKind::WorldTerrain, None, (0..40).map(|i| instance(i, None)).collect(), &mut bk).unwrap();
        let mut patches = Vec::new();
        let mut removed = Vec::new();
        for id in &ids {
            if next(3) != 0 {
                removed.push(*id);
                patches.push(Patch::ObjectRemove { id: *id });
            }
        }
        let left = ids.len() - removed.len();
        for (i, id) in removed.iter().enumerate() {
            // Increasing, equal and backwards positions all have the sequential meaning.
            let index = if round % 2 == 0 { left + i } else { next(left + i + 1) };
            patches.push(Patch::ObjectRestore { layer, index: index as u32, id: *id, content: map.object(*id).unwrap().content().clone() });
        }
        match round % 6 {
            0 => {
                // A duplicate late in the restore batch, after earlier generations were issued.
                if let Some(p) = patches.last().cloned() {
                    patches.push(p);
                }
            }
            1 => patches.push(Patch::ObjectRestore { layer, index: u32::MAX, id: ids[0], content: instance(0, None) }),
            2 => {
                patches.push(Patch::Locked { target: Target::Node(layer), locked: true });
                patches.push(Patch::ObjectRemove { id: ids[0] });
            }
            3 => {
                // Duplicate nested ids: a restore into land colliding with an existing stack.
                let old = map.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Painted { .. })).unwrap();
                let content = land(&mut bk, 0, 64);
                patches.push(Patch::ObjectRestore {
                    layer: map.layer(CoreKind::WorldLand).unwrap().insert_into,
                    index: 0,
                    id: fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor() + 9).unwrap(),
                    content,
                });
                patches.push(Patch::ObjectRestore {
                    layer: map.layer(CoreKind::WorldLand).unwrap().insert_into,
                    index: 0,
                    id: fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor() + 10).unwrap(),
                    content: old.content().clone(),
                });
            }
            4 if patches.len() > 2 => patches.insert(2, patches[0].clone()),
            _ => {}
        }
        let mut each_bk = bk.clone();
        let each = patches.iter().try_fold(map.clone(), |m, p| p.apply(Some(&m), &mut each_bk));
        let mut all_bk = bk.clone();
        let all = Patch::apply_all(&patches, &map, &mut all_bk, &mut Map::with_object);
        assert_eq!(all_bk.ids.floor(), each_bk.ids.floor(), "allocator, round {round}");
        assert_eq!(all_bk.generations.issue().unwrap().get(), each_bk.generations.issue().unwrap().get(), "generation progress, round {round}");
        match (all, each) {
            (Ok(a), Ok(b)) => {
                assert_eq!(a.semantic_hash(), b.semantic_hash(), "round {round}");
                assert_eq!(serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&b).unwrap(), "bytes, round {round}");
                for o in a.objects().iter() {
                    assert_eq!(o.generation().get(), b.object(o.id()).unwrap().generation().get());
                }
            }
            (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string(), "round {round}"),
            pair => panic!("patch routes disagree, round {round}: {pair:?}"),
        }
    }
}

/// The P0c edits made directly on a map, each with the patch that records its result.
pub fn edits(bk: &mut Bookkeeping) -> Vec<(Map, Patch)> {
    let mut out = Vec::new();
    let first = LayerId(fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor()).unwrap());
    let map = Map::new(meta(MapKind::World), bk).unwrap();
    out.push((map.clone(), Patch::CreateMap { meta: meta(MapKind::World), first }));

    let (map, group) = map.with_new_node(CoreKind::WorldWater, None, "Seas", true, bk).unwrap();
    out.push((map.clone(), Patch::NodeAdd { core: CoreKind::WorldWater, parent: None, name: "Seas".into(), group: true, id: group }));
    let (map, bays) = map.with_new_node(CoreKind::WorldWater, Some(group), "Bays", false, bk).unwrap();
    out.push((map.clone(), Patch::NodeAdd { core: CoreKind::WorldWater, parent: Some(group), name: "Bays".into(), group: false, id: bays }));
    let (map, spare) = map.with_new_node(CoreKind::WorldLand, None, "Spare", false, bk).unwrap();
    out.push((map.clone(), Patch::NodeAdd { core: CoreKind::WorldLand, parent: None, name: "Spare".into(), group: false, id: spare }));

    let water = map.layer(CoreKind::WorldWater).unwrap().insert_into;
    let map = map.with_node_moved(water, 2).unwrap();
    out.push((map.clone(), Patch::NodeMove { id: water, to: 2 }));
    let map = map.without_node(spare).unwrap();
    out.push((map.clone(), Patch::NodeRemove { id: spare }));
    let map = map.with_visible(LayerTarget::Node(group), false).unwrap();
    out.push((map.clone(), Patch::Visible { target: Target::Node(group), visible: false }));
    let map = map.with_locked(LayerTarget::Core(CoreKind::WorldNames), true).unwrap();
    out.push((map.clone(), Patch::Locked { target: Target::Core(CoreKind::WorldNames), locked: true }));

    let sheet: PaperSheet = paper(bk);
    let map = map.with_paper(Some(sheet.clone())).unwrap();
    out.push((map.clone(), Patch::Paper { sheet: Some(sheet) }));

    // Polygon land: the content's ids are allocated first, the object's by the edit.
    let content = land(bk, 0, 4096);
    let (map, island) = map.with_new_object(CoreKind::WorldLand, None, content.clone(), bk).unwrap();
    out.push((map.clone(), Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id: island, content }));
    let content = land(bk, 0, 256);
    let (map, bay) = map.with_new_object(CoreKind::WorldWater, Some(bays), content.clone(), bk).unwrap();
    out.push((map.clone(), Patch::ObjectInsert { core: CoreKind::WorldWater, layer: Some(bays), id: bay, content }));
    let bigger = land(bk, 0, 8192);
    let map = map.with_object(island, bigger.clone(), bk).unwrap();
    out.push((map.clone(), Patch::ObjectReplace { id: island, content: bigger }));
    let map = map.without_object(bay).unwrap();
    out.push((map.clone(), Patch::ObjectRemove { id: bay }));

    // A mark group, a stroke appended to it, and the stroke taken off again.
    let content = marks(bk, 1);
    let (map, ink) = map.with_new_object(CoreKind::WorldLand, None, content.clone(), bk).unwrap();
    out.push((map.clone(), Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id: ink, content }));
    let stroke = ribbon(bk, 7000);
    let mut grown = map.object(ink).unwrap().content().clone();
    let fantasymapcraft_doc::Payload::Painted { painted, .. } = &mut grown.payload else { unreachable!() };
    painted.entries.push(stroke.clone());
    let map = map.with_object(ink, grown, bk).unwrap();
    out.push((map.clone(), Patch::StackEdit { id: ink, keep: 1, append: vec![stroke] }));
    let map = map.with_object(ink, out[out.len() - 2].0.object(ink).unwrap().content().clone(), bk).unwrap();
    out.push((map.clone(), Patch::StackEdit { id: ink, keep: 1, append: Vec::new() }));

    // R5: a fill area and a symbol of it, the symbol renamed and locked by its name and lock
    // alone, the layer renamed and half opaque.
    let content = fill_area(0, 4096);
    let (map, area) = map.with_new_object(CoreKind::WorldTerrain, None, content.clone(), bk).unwrap();
    out.push((map.clone(), Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer: None, id: area, content }));
    let content = instance(64, Some((area, 0)));
    let (map, oak) = map.with_new_object(CoreKind::WorldTerrain, None, content.clone(), bk).unwrap();
    out.push((map.clone(), Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer: None, id: oak, content: content.clone() }));
    let map = map.with_object(oak, fantasymapcraft_doc::ObjectContent { name: "Old oak".into(), locked: true, ..content }, bk).unwrap();
    out.push((map.clone(), Patch::ObjectMeta { id: oak, name: "Old oak".into(), locked: true }));
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let map = map.with_node_renamed(terrain, "Woods").unwrap();
    out.push((map.clone(), Patch::NodeRename { id: terrain, name: "Woods".into() }));
    let map = map.with_node_opacity(terrain, 40).unwrap();
    out.push((map.clone(), Patch::NodeOpacity { id: terrain, opacity: 40 }));

    let mut settings = map.settings().clone();
    settings.clip_to_paper = false;
    let map = map.with_settings(settings.clone()).unwrap();
    out.push((map.clone(), Patch::Settings { settings }));

    // R5 WG2: a generation record naming the fill area, then a second one beside it.
    let records = vec![record(1, vec![area])];
    let map = map.with_records(records.clone()).unwrap();
    out.push((map.clone(), Patch::Records { records }));
    let records = vec![record(1, vec![area]), record(2, vec![oak])];
    let map = map.with_records(records.clone()).unwrap();
    out.push((map, Patch::Records { records }));
    out
}

/// A generation record of seed `seed` that made `outputs`.
fn record(seed: u64, outputs: Vec<fantasymapcraft_base::ObjectId>) -> GenerationRecord {
    GenerationRecord {
        recipe: RefId::new("worldgen.land").unwrap(),
        recipe_version: 2,
        seed: Seed(seed),
        params: vec![RecipeParam { name: RefId::new("land_share").unwrap(), value: 0.4 }],
        packs: Vec::new(),
        outputs,
    }
}

#[test]
fn each_patch_replayed_gives_the_same_content_as_its_direct_edit() {
    let mut direct = Bookkeeping::default();
    // Ids handed out and never journalled (an abandoned edit) do not upset the replay.
    direct.ids.allocate_range(5).unwrap();
    let edits = edits(&mut direct);
    let mut session = Bookkeeping::default();
    let mut replayed: Option<Map> = None;
    for (i, (expected, patch)) in edits.iter().enumerate() {
        let bytes = patch.encode(Build::Development).unwrap();
        assert!(bytes.starts_with(&MAGIC) && bytes[4..8] == PATCH_VERSION.to_le_bytes());
        let decoded = Patch::decode(&bytes, Build::Development).unwrap();
        assert_eq!(&decoded, patch, "patch {i} round-trips");
        let next = decoded.apply(replayed.as_ref(), &mut session).unwrap();
        assert_eq!(next.semantic_hash(), expected.semantic_hash(), "patch {i} ({patch:?}) gives the direct edit's content");
        replayed = Some(next);
    }
    assert!(session.ids.floor() <= direct.ids.floor() && session.ids.floor() > 1, "the replay's allocator is past every id it saw");
    // D179: hidden fills use the existing whole-object codec; the frozen visible corpus above
    // retains its bytes and hashes.
    let map = replayed.unwrap();
    let fill = map.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::FillArea(_))).unwrap();
    let mut content = fill.content().clone();
    if let fantasymapcraft_doc::Payload::FillArea(area) = &mut content.payload {
        area.hidden = true;
    }
    let patch = Patch::ObjectReplace { id: fill.id(), content };
    let decoded = Patch::decode(&patch.encode(Build::Development).unwrap(), Build::Development).unwrap();
    assert_eq!(decoded, patch, "hidden state survives the patch codec");
    let hidden = decoded.apply(Some(&map), &mut session).unwrap();
    assert_ne!(hidden.semantic_hash(), map.semantic_hash());
    assert!(matches!(hidden.object(fill.id()).unwrap().payload(), fantasymapcraft_doc::Payload::FillArea(area) if area.hidden));
}

/// R4 K1: a look's partial apply (colours from another pack's look, with map overrides), a full
/// one and an object's restyle, each a patch that replays to its direct edit's content; a rename
/// after a restyle keeps the style (`ObjectMeta` writes none); a look whose pack list leaves out a
/// pack it names is refused when applied.
#[test]
fn look_and_style_patches_replay_as_their_direct_edits() {
    use fantasymapcraft_doc::{LookGroup, LookOverrides, MapLook, ObjectContent, PackItemRef, PackRef, RoleColour, StyleOverrides};
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let island = map.objects().iter().next().unwrap().id();
    let item = |pack: &str, look: &str| PackItemRef { pack: RefId::new(pack).unwrap(), id: RefId::new(look).unwrap() };
    let packs: Vec<PackRef> =
        map.packs().iter().cloned().chain([PackRef { id: RefId::new("other-kit").unwrap(), version: 1, content_hash: [6; 32], name: None }]).collect();
    let ink = |rgba| vec![RoleColour { role: RefId::new("ink").unwrap(), rgba }];
    let partial = MapLook {
        overrides: LookOverrides { colours: ink([9, 9, 9, 255]), grid_opacity: Some(20), outlines: Vec::new() },
        ..map.look().with_group(LookGroup::Colours, Some(item("other-kit", "sepia")))
    };
    let style = StyleOverrides { colours: ink([200, 0, 0, 255]) };

    let mut steps: Vec<(Map, Patch)> = Vec::new();
    let next = map.with_look(partial.clone(), packs.clone()).unwrap();
    steps.push((next.clone(), Patch::Look { look: partial.clone(), packs: packs.clone() }));
    let next = next.with_object(island, ObjectContent { style: style.clone(), ..next.object(island).unwrap().content().clone() }, &mut bk).unwrap();
    steps.push((next.clone(), Patch::ObjectStyle { id: island, style: style.clone() }));
    let next = next.with_object(island, ObjectContent { name: "Isle".into(), ..next.object(island).unwrap().content().clone() }, &mut bk).unwrap();
    steps.push((next.clone(), Patch::ObjectMeta { id: island, name: "Isle".into(), locked: false }));
    let full = MapLook::uniform(item("other-kit", "sepia"));
    let next = next.with_look(full.clone(), packs.clone()).unwrap();
    steps.push((next, Patch::Look { look: full, packs: packs.clone() }));

    let mut replayed = map.clone();
    let mut session = bk.clone();
    for (i, (expected, patch)) in steps.iter().enumerate() {
        let decoded = Patch::decode(&patch.encode(Build::Development).unwrap(), Build::Development).unwrap();
        assert_eq!(&decoded, patch, "step {i} round-trips");
        replayed = decoded.apply(Some(&replayed), &mut session).unwrap();
        assert_eq!(replayed.semantic_hash(), expected.semantic_hash(), "step {i} ({patch:?}) gives its direct edit's content");
    }
    assert_eq!(replayed.object(island).unwrap().content().style, style, "the rename kept the style, and so did the look's change");
    let missing = Patch::Look { look: partial, packs: map.packs().to_vec() };
    assert!(missing.apply(Some(&map), &mut bk.clone()).is_err(), "a look naming a pack its list leaves out");
}

/// The bytes a patch had while a map's settings had a grain, `tooth`, made of its seed: what was recorded of patches then is held against them.
fn as_before(bytes: Vec<u8>) -> Vec<u8> {
    let text = String::from_utf8(bytes).unwrap();
    let with = [true, false].map(|on| (format!(r#""clip_to_paper":{on}"#), format!(r#""clip_to_paper":{on},"tooth":{{"seed":42,"scale":1.0}}"#)));
    with.iter().fold(text, |text, (now, then)| text.replacen(now, then, 1)).into_bytes()
}

/// A journal of the draft from before may give a sheet the frame and wear, and a map the grain, that are gone: its patches are read without
/// them. One that puts in what no edit made, a compass of the old kind, is refused.
#[test]
fn a_patch_with_the_fields_that_are_gone_is_read_without_them() {
    let read = |patch: &serde_json::Value| Patch::decode(&[b"FMP0\0\0\0\0".as_slice(), patch.to_string().as_bytes()].concat(), Build::Development);
    let now = edits(&mut Bookkeeping::default()).into_iter().find(|(_, p)| matches!(p, Patch::Paper { sheet: Some(_) })).unwrap().1;
    let mut then = serde_json::to_value(&now).unwrap();
    let sheet = &mut then["paper"]["sheet"];
    (sheet["frame"], sheet["wear"]) = (serde_json::json!({ "pack": "core", "id": "frame.double" }), 7.into());
    assert_eq!(read(&then).unwrap(), now);
    then["paper"]["sheet"]["glow"] = 1.into();
    assert!(read(&then).is_err(), "nothing else is stepped over");
    let content = serde_json::json!({ "name": "", "locked": false, "payload": { "decoration": { "compass": { "symbol": {}, "xform": {} } } } });
    assert!(read(&serde_json::json!({ "object_insert": { "core": "world.finish", "layer": null, "id": 9, "content": content } })).is_err());
}

/// The way round for such a patch lets no damage by: a field twice, or a name nobody knows, is refused with something gone beside it and without.
#[test]
fn damage_in_a_drafts_patch_is_not_stepped_over() {
    let read = |body: &str| Patch::decode(&[b"FMP0\0\0\0\0".as_slice(), body.as_bytes()].concat(), Build::Development);
    let tooth = r#""tooth":{"seed":42,"scale":1.0}"#;
    let settings = |fields: &str| format!(r#"{{"settings":{{"settings":{{{fields}}}}}}}"#);
    let clip = r#""clip_to_paper":true"#;
    assert!(read(&settings(clip)).is_ok() && read(&settings(&format!("{clip},{tooth}"))).is_ok() && read(&settings(&format!("{tooth},{clip}"))).is_ok());
    for bad in [
        format!("{clip},{clip}"),
        format!("{clip},{tooth},{clip}"),
        format!("{clip},{tooth},{tooth}"),
        format!(r#"{clip},{tooth},"gloss":1"#),
        format!(r#"{clip},"tooth":{{"seed":42}}"#),
        format!(r#"{clip},"tooth":null"#),
        format!(r#"{clip},"frame":{{"pack":"core","id":"frame.double"}}"#),
    ] {
        assert!(read(&settings(&bad)).is_err(), "{bad}");
    }
    assert!(read(&format!(r#"{{"settings":{{"settings":{{{clip},{tooth}}},"settings":{{{clip}}}}}}}"#)).is_err(), "the settings twice");
    assert!(read(&format!("{} 1", settings(&format!("{clip},{tooth}")))).is_err(), "more after it");
}

/// The records patch is additive (D103): every patch an earlier build could write encodes to the
/// same bytes as it did then, so the journals it wrote read and replay unchanged
/// ([`each_patch_replayed_gives_the_same_content_as_its_direct_edit`] replays them). The digest
/// of their encodings was recorded before the variant was added: an exact value, as a byte
/// compatibility contract is (a departure from rule 28, like `worldgen`'s recipe digests).
#[test]
fn the_patches_written_before_the_records_patch_keep_their_bytes() {
    let mut h = fantasymapcraft_base::blake3::Hasher::new();
    for (_, p) in edits(&mut Bookkeeping::default()).iter().filter(|(_, p)| !matches!(p, Patch::Records { .. })) {
        h.update(&as_before(p.encode(Build::Development).unwrap()));
    }
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "2d8d5339533dcaf84bc9b74a2fc3a87f8bacf4f44452337cbc81df9cecd6b06c");
    // The restore variants undo and redo write, which `edits` does not make (recorded the same way).
    let mut h = fantasymapcraft_base::blake3::Hasher::new();
    for p in &restores() {
        h.update(&p.encode(Build::Development).unwrap());
    }
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "fc7c490ca6fd195145e1661a82573ca1d44d5b669cf571bc21e30ed86c440a2a");
}

/// The restore variants undo and redo write, which [`edits`] does not make.
fn restores() -> [Patch; 3] {
    let id = |n| fantasymapcraft_base::ObjectId::from_raw(n).unwrap();
    [
        Patch::NodeRestore { core: CoreKind::WorldWater, index: 1, id: LayerId(id(900)), parent: None, name: "Lakes".into(), group: true },
        Patch::NodeRestore { core: CoreKind::WorldLand, index: 0, id: LayerId(id(901)), parent: Some(LayerId(id(900))), name: "Isles".into(), group: false },
        Patch::ObjectRestore { layer: LayerId(id(901)), index: 0, id: id(902), content: crate::land(&mut Bookkeeping::default(), 0, 512) },
    ]
}

#[test]
fn patches_that_would_not_replay_the_same_are_refused() {
    let mut bk = Bookkeeping::default();
    let edits = edits(&mut bk);
    let (map, create) = &edits[0];
    assert_eq!(create.apply(Some(map), &mut bk.clone()).unwrap_err(), FormatError::MapExists);
    let (_, add) = &edits[1];
    assert_eq!(add.apply(None, &mut Bookkeeping::default()).unwrap_err(), FormatError::NoMap);

    // An allocator already past the recorded id would give the node another one.
    let Patch::NodeAdd { id, .. } = add else { unreachable!() };
    let mut ahead = Bookkeeping::default();
    ahead.ids.raise_floor(id.0.raw() + 1);
    let replayed = create.apply(None, &mut Bookkeeping::default()).unwrap();
    assert_eq!(add.apply(Some(&replayed), &mut ahead).unwrap_err(), FormatError::IdMismatch { expected: id.0 });

    // The same refusal for a patch that allocates an object, not a node, and it changes nothing:
    // refused before the allocator is touched, so no id is handed out on the way to the refusal.
    let insert = edits
        .iter()
        .find_map(|(_, p)| match p {
            Patch::ObjectInsert { id, .. } => Some(*id),
            _ => None,
        })
        .unwrap();
    let mut ahead_of_object = Bookkeeping::default();
    ahead_of_object.ids.raise_floor(insert.raw() + 1);
    let object_insert = edits
        .iter()
        .find_map(|(_, p)| match p {
            p @ Patch::ObjectInsert { id, .. } if *id == insert => Some(p.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(object_insert.apply(Some(&replayed), &mut ahead_of_object).unwrap_err(), FormatError::IdMismatch { expected: insert });
    assert_eq!(ahead_of_object.ids.floor(), insert.raw() + 1, "the refused replay handed out nothing");

    // While the format is a draft, release builds neither write nor read patches; a wrong magic or version is not a patch.
    let refused = bundle::DRAFT.then_some(FormatError::Unstable);
    assert_eq!(add.encode(Build::Release).err(), refused);
    let bytes = add.encode(Build::Development).unwrap();
    assert_eq!(Patch::decode(&bytes, Build::Release).err(), refused);
    let mut newer = bytes.clone();
    newer[4] = 1;
    assert_eq!(Patch::decode(&newer, Build::Development).unwrap_err(), FormatError::UnknownVersion { version: 1 });
    let mut foreign = bytes.clone();
    foreign[0] = b'X';
    assert!(matches!(Patch::decode(&foreign, Build::Development), Err(FormatError::NotAMap { .. })));
    assert!(matches!(Patch::decode(&bytes[..6], Build::Development), Err(FormatError::NotAMap { .. })));

    // A name over the cap is refused while it is read, in every patch that carries one.
    let object = fantasymapcraft_base::ObjectId::from_raw(1).unwrap();
    let long = "n".repeat(300);
    for patch in [
        Patch::NodeAdd { core: CoreKind::WorldWater, parent: None, name: long.clone(), group: false, id: *id },
        Patch::NodeRename { id: *id, name: long.clone() },
        Patch::ObjectMeta { id: object, name: long.clone(), locked: false },
    ] {
        let bytes = patch.encode(Build::Development).unwrap();
        assert!(matches!(Patch::decode(&bytes, Build::Development), Err(FormatError::Parse { .. })), "{patch:?}");
    }
    // An opacity past full decodes, and is refused where it is applied.
    let (map, _) = &edits[edits.len() - 1];
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let opaque = Patch::NodeOpacity { id: terrain, opacity: 101 };
    assert!(matches!(opaque.apply(Some(map), &mut bk.clone()), Err(FormatError::Doc(_))));
}

#[test]
fn a_stroke_recovery_envelope_round_trips_and_what_could_not_be_replayed_is_refused() {
    use fantasymapcraft_format::StrokeRecovery;
    let envelope = crate::envelope(40);
    let bytes = envelope.encode(Build::Development).unwrap();
    assert_eq!(StrokeRecovery::decode(&bytes, Build::Development).unwrap(), envelope, "everything it holds comes back");
    assert_eq!(StrokeRecovery::decode(&bytes, Build::Release).is_err(), bundle::DRAFT, "a draft is development only");

    // A stroke of the brush's own roughness is written as it was before strokes had one.
    let plain = StrokeRecovery { roughness: None, ..envelope.clone() };
    let old = plain.encode(Build::Development).unwrap();
    assert_eq!((old[4], old.len() + 8), (1, bytes.len()), "the first version, without it");
    assert_eq!(StrokeRecovery::decode(&old, Build::Development).unwrap(), plain);

    // Each way of being named for one piece of land is its own; the two there were first are written as they were.
    let land = fantasymapcraft_base::ObjectId::from_raw(9).unwrap();
    use fantasymapcraft_format::RecoveryTarget::{Object, Through, Within};
    let written = [Object(land), Through(land), Within(land)].map(|target| {
        let e = StrokeRecovery { target, ..envelope.clone() };
        let bytes = e.encode(Build::Development).unwrap();
        assert_eq!(StrokeRecovery::decode(&bytes, Build::Development).unwrap(), e);
        bytes
    });
    let differ = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a != b).map(|(a, b)| (*a, *b)).collect::<Vec<_>>();
    assert_eq!((differ(&written[0], &written[1]), differ(&written[0], &written[2])), (vec![(0, 2)], vec![(0, 3)]));

    // What a re-application could not use is refused on both sides.
    let mut too_rough = envelope.clone();
    too_rough.roughness = Some(4.5);
    let mut back_in_time = envelope.clone();
    back_in_time.samples.swap(3, 4);
    let mut no_samples = envelope.clone();
    no_samples.samples.clear();
    let mut bad_scale = envelope.clone();
    bad_scale.draw_scale = f64::NAN;
    let mut no_ids = envelope.clone();
    no_ids.reserved = Some((fantasymapcraft_base::ObjectId::from_raw(30).unwrap(), 30));
    let derived = |raw: u64| fantasymapcraft_base::ObjectId::from_raw(raw).unwrap();
    let mut derived_target = envelope.clone();
    derived_target.target = fantasymapcraft_format::RecoveryTarget::Object(derived((1 << 63) | 9));
    let mut derived_layer = envelope.clone();
    derived_layer.target = fantasymapcraft_format::RecoveryTarget::New {
        kind: fantasymapcraft_doc::PaintedKind::MarkGroup,
        core: CoreKind::WorldLand,
        layer: Some(LayerId(derived((1 << 63) | 9))),
    };
    let mut derived_ids = envelope.clone();
    derived_ids.reserved = Some((derived((1 << 63) | 30), 32));
    for bad in [too_rough, back_in_time, no_samples, bad_scale, no_ids, derived_target, derived_layer, derived_ids] {
        assert!(bad.encode(Build::Development).is_err(), "{bad:?}");
    }
    // The same bad ids, as bytes written past the encoder, are refused by the reader too. The
    // envelope's layout here: header, transaction and invocation, then its target (a new mark
    // group in core layer `world.land`, user layer 9) and its reserved range (30 to 32).
    let layer_at = bytes.windows(10).position(|w| w == b"world.land").unwrap() + 10;
    assert_eq!(bytes[layer_at..layer_at + 8], 9u64.to_le_bytes(), "the layer the offsets name");
    let target_at = layer_at - 13;
    assert_eq!(bytes[target_at], 1, "a new-object target");
    let reserved_at = layer_at + 8;
    assert_eq!(bytes[reserved_at..reserved_at + 8], 30u64.to_le_bytes(), "the reserved range the offsets name");
    let mut derived_layer_bytes = bytes.clone();
    derived_layer_bytes[layer_at..layer_at + 8].copy_from_slice(&((1u64 << 63) | 9).to_le_bytes());
    let derived_target_bytes = [bytes[..target_at].to_vec(), vec![0], ((1u64 << 63) | 9).to_le_bytes().to_vec(), bytes[reserved_at..].to_vec()].concat();
    let mut bad_range_bytes = bytes.clone();
    bad_range_bytes[reserved_at + 8..reserved_at + 16].copy_from_slice(&30u64.to_le_bytes());
    for crafted in [derived_layer_bytes, derived_target_bytes, bad_range_bytes] {
        assert!(StrokeRecovery::decode(&crafted, Build::Development).is_err());
    }
    // A sample out of range, written past the encoder, is refused by the reader.
    let pressure = bytes.windows(4).rposition(|w| w == 0.5f32.to_le_bytes()).unwrap();
    let mut out_of_range = bytes.clone();
    out_of_range[pressure..pressure + 4].copy_from_slice(&2.0f32.to_le_bytes());
    assert!(StrokeRecovery::decode(&out_of_range, Build::Development).is_err());
}

/// The engine reserves [`max_envelope_bytes`] of the backlog before a stroke is drawn: no envelope
/// is larger, with the longest texts and every optional field, up to the most samples.
#[test]
fn the_largest_envelope_fits_one_reservation() {
    use fantasymapcraft_base::InvocationId;
    use fantasymapcraft_brush_model::BrushId;
    use fantasymapcraft_format::patch::{MAX_RECOVERY_SAMPLES, max_envelope_bytes};
    let longest = |ok: &dyn Fn(&str) -> bool| (1..=255).rev().map(|n| "a".repeat(n)).find(|s| ok(s)).unwrap();
    let mut e = crate::envelope(1);
    e.invocation = InvocationId::new(longest(&|s| InvocationId::new(s).is_some()));
    e.brush.id = BrushId::new(longest(&|s| BrushId::new(s).is_ok())).unwrap();
    for n in [1, 2, MAX_RECOVERY_SAMPLES] {
        e.samples = vec![e.samples[0]; n];
        assert!(e.encode(Build::Development).unwrap().len() <= max_envelope_bytes(n), "{n} samples");
    }
}

/// `v` with every member named `key` removed, at any depth.
fn without(v: &mut serde_json::Value, key: &str) {
    match v {
        serde_json::Value::Object(m) => {
            m.remove(key);
            m.values_mut().for_each(|v| without(v, key));
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(|v| without(v, key)),
        _ => {}
    }
}

#[test]
fn a_patch_written_before_river_recipes_reads_as_recipe_1_without_irregularity() {
    use fantasymapcraft_base::ObjectId;
    use fantasymapcraft_doc::{LineShape, Payload};

    let [(core, content), ..] = crate::lines_and_labels(ObjectId::from_raw(1).unwrap());
    let patch = Patch::ObjectInsert { core, layer: None, id: ObjectId::from_raw(77).unwrap(), content };
    let bytes = patch.encode(Build::Development).unwrap();
    let (header, body) = bytes.split_at(MAGIC.len() + PATCH_VERSION.to_le_bytes().len());
    let mut v: serde_json::Value = serde_json::from_slice(body).unwrap();
    without(&mut v, "recipe_version");
    without(&mut v, "irregularity");
    let old = [header, &serde_json::to_vec(&v).unwrap()].concat();
    assert_ne!(old, bytes, "the patch held neither field");
    let Patch::ObjectInsert { content, .. } = Patch::decode(&old, Build::Development).unwrap() else { panic!("not an insert") };
    let Payload::Line(line) = content.payload else { panic!("not a line") };
    let LineShape::River { preset, recipe_version, .. } = line.shape else { panic!("not a river") };
    assert_eq!((recipe_version, preset.irregularity), (1, 0.0));
}

/// The patches before parts (P1b-D3a), as a build of that time wrote them: [`edits`] then
/// [`restores`], each `length u32 LE | bytes`. Made by this crate's own encoder at `e93ca93` (the
/// encodings `the_patches_written_before_the_records_patch_keep_their_bytes` checks, and the
/// records patch after them); our own work, no outside source.
const BEFORE_PARTS: &[u8] = include_bytes!("fixtures/patches-before-parts.bin");

/// The frozen records of [`BEFORE_PARTS`].
fn frozen() -> Vec<&'static [u8]> {
    let (mut rest, mut out) = (BEFORE_PARTS, Vec::new());
    while !rest.is_empty() {
        let (len, tail) = rest.split_at(4);
        let (bytes, tail) = tail.split_at(u32::from_le_bytes(len.try_into().unwrap()) as usize);
        out.push(bytes);
        rest = tail;
    }
    out
}

/// Parts are additive: the patches written before them, the records patch included, are read from
/// their frozen bytes (not freshly encoded ones) and replay to the content of their direct edits,
/// and every patch that fits one record is still written as exactly those bytes, whole.
#[test]
fn the_patches_written_before_parts_keep_their_bytes_and_replay_from_frozen_bytes() {
    let mut direct = Bookkeeping::default();
    let edits = edits(&mut direct);
    let restores = restores();
    let frozen = frozen();
    assert_eq!(frozen.len(), edits.len() + restores.len(), "the fixture holds every edit and restore");
    let (mut session, mut replayed) = (Bookkeeping::default(), None::<Map>);
    for (i, ((expected, patch), bytes)) in edits.iter().zip(&frozen).enumerate() {
        let decoded = Patch::decode(bytes, Build::Development).unwrap();
        assert_eq!(&decoded, patch, "frozen patch {i} reads as the patch it recorded");
        let next = decoded.apply(replayed.as_ref(), &mut session).unwrap();
        assert_eq!(next.semantic_hash(), expected.semantic_hash(), "frozen patch {i} replays to its direct edit");
        replayed = Some(next);
    }
    for (p, bytes) in edits.iter().map(|(_, p)| p).chain(&restores).zip(&frozen) {
        assert_eq!(Patch::decode(bytes, Build::Development).unwrap(), *p);
        let Records::Whole(now) = p.encode_records(Build::Development, MAX_PATCH_BYTES).unwrap() else { panic!("{p:?} is still written whole, as before") };
        assert!(as_before(now) == *bytes, "{p:?} is still written as before");
    }
}

/// docs/map-format.md 4.5: a map is made with version 1's core layers and no others, whatever layers its kind has by then, and its layers are
/// numbered from the first id, bottom to top. A journal begins with the making of its map and names no layer but the first, so with one more the
/// ids of every edit after it would name something else. This list never changes; a later layer comes with the edit that first needs it (5.2).
#[test]
fn a_map_is_made_with_version_ones_layers_and_their_ids_for_ever() {
    let lists: [(MapKind, &[&str]); 3] = [
        (MapKind::World, &["world.paper", "world.land", "world.water", "world.terrain", "world.places", "world.realms", "world.names", "world.finish"]),
        (MapKind::City, &["city.paper", "city.ground", "city.water", "city.streets", "city.walls", "city.buildings", "city.names", "city.finish"]),
        (MapKind::Battle, &["battle.ground", "battle.floors", "battle.walls", "battle.openings", "battle.props", "battle.notes", "battle.grid"]),
    ];
    for (kind, layers) in lists {
        let mut bk = Bookkeeping::default();
        let first = LayerId(fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor()).unwrap());
        let made = Patch::CreateMap { meta: meta(kind), first }.apply(None, &mut bk).unwrap();
        let ids = |m: &Map| m.layers().iter().map(|l| (l.kind.id(), l.insert_into.0.raw(), l.nodes.len())).collect::<Vec<_>>();
        let want: Vec<_> = layers.iter().zip(first.0.raw()..).map(|(&core, id)| (core, id, 1)).collect();
        assert_eq!(ids(&made), want, "{kind:?}");
        assert_eq!(bk.ids.floor(), first.0.raw() + layers.len() as u64, "and the next id is the first edit's");
    }
}

/// Feeds `parts` to one assembler, as replay reads one group: the patches it gives, or the first
/// refusal (also a group that ends inside a patch).
fn assemble(parts: &[Vec<u8>]) -> Result<Vec<Patch>, FormatError> {
    let mut a = Assembler::new();
    let mut out = Vec::new();
    for p in parts {
        out.extend(a.push(p, Build::Development)?);
    }
    a.finish().map(|()| out)
}

/// Any patch kind (D109) past its record is written as parts that each fit a journal record and
/// assemble to it again: every edit of [`edits`] cut small, and a coast past one 16 MiB record at
/// the journal's own split, which [`Patch::encode`] refuses whole.
#[test]
fn a_patch_past_one_record_is_written_as_parts_that_assemble_to_it() {
    // The smallest split: a patch no longer than one part's header stays whole (a part would be
    // longer), every other one is cut into parts of one byte or more.
    let split = PART_HEADER + 1;
    let mut parted = 0;
    for (_, p) in edits(&mut Bookkeeping::default()) {
        let bytes = p.encode(Build::Development).unwrap();
        match p.encode_records(Build::Development, split).unwrap() {
            Records::Whole(whole) => assert!(whole == bytes && bytes.len() <= split, "{p:?}"),
            Records::Parts(parts) => {
                parted += 1;
                assert!(parts.len() >= 2 && parts.iter().all(|r| r.len() <= split), "{p:?}");
                assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), stored_len(bytes.len(), split), "the stored length is the parts'");
                assert_eq!(assemble(&parts).unwrap(), std::slice::from_ref(&p), "{p:?} assembles to itself");
            }
        }
    }
    assert!(parted * 2 > edits(&mut Bookkeeping::default()).len(), "most kinds were cut: {parted}");
    let mut bk = Bookkeeping::default();
    let content = coast(&mut bk, 160_000);
    let p = Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id: fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor()).unwrap(), content };
    assert!(matches!(p.encode(Build::Development), Err(FormatError::TooLarge { .. })), "past one record whole");
    let Records::Parts(parts) = p.encode_records(Build::Development, MAX_PATCH_BYTES).unwrap() else { panic!("not in parts") };
    assert!(parts.len() >= 2 && parts.iter().all(|r| r.len() <= MAX_PAYLOAD), "every part fits a journal record");
    assert_eq!(assemble(&parts).unwrap(), [p]);
}

/// Assembly takes a patch's parts only in order, complete, all of one patch, each as long as its
/// place says: a missing, repeated, swapped, foreign, cut or altered part, a part with another
/// count or length, and a group that ends inside a patch are refused, never applied.
#[test]
fn parts_out_of_order_missing_repeated_mixed_cut_or_altered_are_refused() {
    let mut bk = Bookkeeping::default();
    let parts_of = |p: &Patch| match p.encode_records(Build::Development, PART_HEADER + 64).unwrap() {
        Records::Parts(parts) => parts,
        Records::Whole(_) => panic!("whole"),
    };
    let a = parts_of(&Patch::ObjectReplace { id: fantasymapcraft_base::ObjectId::from_raw(77).unwrap(), content: land(&mut bk, 0, 4096) });
    let b = parts_of(&Patch::ObjectReplace { id: fantasymapcraft_base::ObjectId::from_raw(77).unwrap(), content: land(&mut bk, 64, 4096) });
    assert!(a.len() >= 4 && a.len() == b.len());
    assert_eq!(assemble(&[a.clone(), b.clone()].concat()).unwrap().len(), 2, "two patches in parts, one after the other");
    let set = |part: &[u8], at: usize, word: &[u8]| {
        let mut p = part.to_vec();
        p[at..at + word.len()].copy_from_slice(word);
        p
    };
    let n = a.len();
    let cases: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("the last part missing", a[..n - 1].to_vec()),
        ("the first part missing", a[1..].to_vec()),
        ("a middle part missing", [&a[..1], &a[2..]].concat()),
        ("a part repeated", [&a[..2], &a[1..]].concat()),
        ("two parts swapped", [&a[..1], &a[2..3], &a[1..2], &a[3..]].concat()),
        ("another patch's part", [&a[..1], &b[1..2], &a[2..]].concat()),
        ("a part cut short", [&a[..1], &[a[1][..a[1].len() - 1].to_vec()][..], &a[2..]].concat()),
        ("a part with a byte more", [&a[..1], &[[a[1].clone(), vec![b' ']].concat()][..], &a[2..]].concat()),
        ("a body byte altered", [&a[..1], &[set(&a[1], PART_HEADER + 3, &[a[1][PART_HEADER + 3] ^ 1])][..], &a[2..]].concat()),
        ("a count changed", a.iter().map(|p| set(p, 12, &(n as u32 + 1).to_le_bytes())).collect()),
        ("a part length changed", a.iter().map(|p| set(p, 24, &63u32.to_le_bytes())).collect()),
        ("a total changed", a.iter().map(|p| set(p, 16, &(u64::from_le_bytes(p[16..24].try_into().unwrap()) - 1).to_le_bytes())).collect()),
        ("a total past a group", a.iter().map(|p| set(p, 16, &(MAX_PARTED_BYTES as u64 + 1).to_le_bytes())).collect()),
        ("one part alone", vec![set(&a[0], 12, &1u32.to_le_bytes())]),
        ("another version", a.iter().map(|p| set(p, 4, &1u32.to_le_bytes())).collect()),
        ("not a part", vec![Patch::ObjectRemove { id: fantasymapcraft_base::ObjectId::from_raw(77).unwrap() }.encode(Build::Development).unwrap()]),
    ];
    for (what, parts) in cases {
        assert!(assemble(&parts).is_err(), "{what} is refused");
    }
    // While the format is a draft, a release build reads no part, as it reads no patch.
    assert_eq!(Assembler::new().push(&a[0], Build::Release).err(), bundle::DRAFT.then_some(FormatError::Unstable));
    assert_eq!(a.first().map(|p| &p[..4]), Some(&PART_MAGIC[..]));
}

/// One version of a coast of `n` vertices for the chunk patch tests: the crenellated coast of
/// [`crate::coast`], with the vertices `at..at + 8` of its top pushed `depth` quanta into the land
/// when `notch` is given; the spans of every edge the version `like` has kept as they are (with
/// their owners), every other edge owned by `owner`, segment 0. Shares with `like` what it can.
pub fn coast_version(
    n: i64,
    notch: Option<(i64, i64)>,
    like: Option<&fantasymapcraft_brush_model::Outline>,
    owner: fantasymapcraft_brush_model::Owner,
) -> fantasymapcraft_brush_model::Outline {
    coast_spans_from(n, notch, like, like, owner)
}

/// [`coast_version`] with the spans of `spans_from`'s edges, sharing what it can with `like`.
fn coast_spans_from(
    n: i64,
    notch: Option<(i64, i64)>,
    spans_from: Option<&fantasymapcraft_brush_model::Outline>,
    like: Option<&fantasymapcraft_brush_model::Outline>,
    owner: fantasymapcraft_brush_model::Owner,
) -> fantasymapcraft_brush_model::Outline {
    use fantasymapcraft_brush_model::outline::OwnerInterval;
    use fantasymapcraft_brush_model::{Outline, OwnerSpan};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let mut points = vec![GridPoint::new(0, 0), GridPoint::new(4 * n + 8, 0)];
    points.extend((0..n).rev().map(|i| {
        let dip = notch.filter(|(at, _)| (*at..*at + 8).contains(&i)).map_or(0, |(_, d)| d);
        GridPoint::new(4 * i + 4, 100_000 + (i % 2) * 1000 - dip)
    }));
    let region = MultiPolygon::new([Polygon::new(Ring::new(points, &fantasymapcraft_base::Limits::default()).unwrap(), [])]);
    let mut kept = std::collections::BTreeMap::new();
    if let Some(o) = spans_from {
        for ring in o.rings() {
            for (a, b, spans) in ring.edge_spans() {
                kept.insert((a, b), spans.to_vec());
            }
        }
    }
    let spans = region
        .rings()
        .map(|r| {
            r.edges()
                .flat_map(|(a, b)| {
                    kept.get(&(a, b)).cloned().unwrap_or_else(|| vec![OwnerSpan { from: a, interval: OwnerInterval { owner, segment: 0, t: [0.0, 1.0] } }])
                })
                .collect()
        })
        .collect();
    match like {
        Some(o) => Outline::new_sharing(region, spans, o).unwrap(),
        None => Outline::new(region, spans).unwrap(),
    }
}

/// E11 (plan P1b §1, `format`'s half; the engine's routes are checked in `engine/it`): no patch
/// between two versions of a map writes a painted object whole when its outline or base changed.
/// A coast of 60,000 vertices goes through what the engine's paths do to a painted object: a
/// stroke added with its outline change, a deep edit under it, the stroke taken off again, a base
/// set (settling) and cleared, a rename and a lock with an outline change, and an outline made
/// apart, sharing nothing. Between every two versions, both ways (redo and undo), [`diff`] writes
/// the coast as a `PaintedEdit` (a `StackEdit` when only its entries changed), never as an
/// `ObjectReplace` or `ObjectRestore`; it is the one builder's patch (`painted_patch`, what
/// staging writes); every local edit's record is a small fraction of the coast's; and the patches,
/// read back from their bytes, replay to the target.
#[test]
fn every_outline_change_is_a_chunk_patch_never_the_whole_object() {
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Entry, EntryContent, Mode, Owner, PolygonEntry};
    use fantasymapcraft_doc::{ObjectContent, Payload};
    use fantasymapcraft_format::{diff, painted_patch};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let n = 60_000;
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, coast) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, n), &mut bk).unwrap();
    let first_free = bk.ids.floor();
    let whole = serde_json::to_vec(map.object(coast).unwrap().content()).unwrap().len();
    let painted = |m: &Map| match m.object(coast).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let set = |m: &Map, f: &dyn Fn(&mut ObjectContent), bk: &mut Bookkeeping| {
        let mut c = m.object(coast).unwrap().content().clone();
        f(&mut c);
        m.with_object(coast, c, bk).unwrap()
    };
    let with_painted = |p: fantasymapcraft_brush_model::Painted| {
        move |c: &mut ObjectContent| {
            let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
            *painted = p.clone();
        }
    };
    let fill = |bk: &mut Bookkeeping, seed: u64| {
        let ring = Ring::new([(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap();
        Entry::polygon(PolygonEntry {
            id: bk.ids.allocate().unwrap(),
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: fantasymapcraft_base::Seed(seed),
            mode: Mode::Add,
            body: MultiPolygon::new([Polygon::new(ring, [])]),
            tips: None,
        })
        .unwrap()
    };

    let mut versions = vec![(map.clone(), true)];
    // A stroke: a new entry, its notch in the coast.
    let base = painted(&map);
    let stroke = fill(&mut bk, 1);
    let mut p = base.clone();
    p.entries.push(stroke.clone());
    p.outline = coast_version(n, Some((30_000, 2_000)), Some(&base.outline), Owner::Entry(stroke.id()));
    let stroked = set(&map, &with_painted(p.clone()), &mut bk);
    versions.push((stroked.clone(), true));
    // A deep edit: a second stroke, then the first one restyled under it (the stack above the
    // common prefix written again), its notch deeper.
    let second = fill(&mut bk, 2);
    let mut q = p.clone();
    q.entries.push(second.clone());
    q.outline = coast_version(n, Some((30_000, 3_000)), Some(&p.outline), Owner::Entry(second.id()));
    let twice = set(&stroked, &with_painted(q.clone()), &mut bk);
    versions.push((twice.clone(), true));
    let mut r = q.clone();
    {
        let mut changed = r.entries[1].to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.seed = fantasymapcraft_base::Seed(9);
        }
        r.entries[1] = Entry::new(changed).unwrap();
    }
    r.outline = coast_version(n, Some((30_000, 2_500)), Some(&q.outline), Owner::Entry(second.id()));
    let deep = set(&twice, &with_painted(r.clone()), &mut bk);
    versions.push((deep.clone(), true));
    // The strokes taken off: the coast as it was, by content (a version made sharing it).
    let mut s = r.clone();
    s.entries.truncate(1);
    s.outline = coast_spans_from(n, None, Some(&base.outline), Some(&r.outline), Owner::Entry(base.entries[0].id()));
    let erased = set(&deep, &with_painted(s.clone()), &mut bk);
    versions.push((erased.clone(), true));
    // Settling: the stack into a base whose one run owns the outline (every chunk's owners
    // change), then the base cleared again.
    let run = bk.ids.allocate().unwrap();
    let mut t = s.clone();
    let settled_outline = s.outline.with_owners(&|_| Owner::BaseRun(run));
    t.base = Some(Base {
        outline: settled_outline.clone(),
        runs: vec![
            BaseRun::new(BaseRunContent {
                id: run,
                brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                seed: fantasymapcraft_base::Seed(3),
                overrides: Default::default(),
                channels: Vec::new(),
                settled: None,
            })
            .unwrap(),
        ],
    });
    t.entries.clear();
    t.outline = settled_outline;
    let settled = set(&erased, &with_painted(t.clone()), &mut bk);
    versions.push((settled.clone(), false));
    let mut u = t.clone();
    u.base = None;
    u.entries = vec![base.entries[0].clone()];
    u.outline = t.outline.with_owners(&|_| Owner::Entry(u.entries[0].id()));
    let cleared = set(&settled, &with_painted(u.clone()), &mut bk);
    versions.push((cleared.clone(), false));
    // Renamed and locked with an outline change; then an outline made apart, sharing nothing.
    let mut v = u.clone();
    v.outline = coast_version(n, Some((10_000, 1_500)), Some(&u.outline), Owner::Entry(u.entries[0].id()));
    let renamed = set(
        &cleared,
        &|c| {
            with_painted(v.clone())(c);
            c.name = "Mainland".into();
            c.locked = true;
        },
        &mut bk,
    );
    versions.push((renamed.clone(), true));
    let unlocked = set(&renamed, &|c| c.locked = false, &mut bk);
    let mut w = v.clone();
    w.outline = coast_version(n, Some((10_000, 1_500)), None, Owner::Entry(u.entries[0].id()));
    w.outline = w.outline.with_owners(&|o| o);
    let apart = set(&unlocked, &with_painted(w), &mut bk);
    versions.push((unlocked, true));
    versions.push((apart, false));

    let (mut edits, mut local) = (0, 0);
    for pair in versions.windows(2) {
        let [(a, _), (b, small)] = pair else { unreachable!() };
        for (from, to) in [(a, b), (b, a)] {
            let patches = diff(from, to).unwrap();
            let whole_writes =
                patches.iter().filter(|p| matches!(p, Patch::ObjectReplace { id, .. } | Patch::ObjectRestore { id, .. } if *id == coast)).count();
            assert_eq!(whole_writes, 0, "the coast was written whole: {patches:?}");
            let (pa, pb) = (painted(from), painted(to));
            if pa.outline != pb.outline || pa.base != pb.base {
                // A deep edit (one entry below the top replaced or taken out) is a `StackEntryEdit`
                // since P1b-T3 (D128), a settle or its undo a `StackSettle` since P1b-T4 (D130),
                // every other change a `PaintedEdit`.
                let edit: Vec<&Patch> = patches
                    .iter()
                    .filter(|p| matches!(p, Patch::PaintedEdit { id, .. } | Patch::StackEntryEdit { id, .. } | Patch::StackSettle { id, .. } if *id == coast))
                    .collect();
                assert_eq!(edit.len(), 1, "one chunk patch for the coast: {patches:?}");
                let built = painted_patch(coast, &pa, &pb, &mut DeltaWork::default()).unwrap();
                assert_eq!(*edit[0], built, "diff writes the builder's patch");
                edits += 1;
                let bytes = edit[0].encode(Build::Development).unwrap().len();
                if *small {
                    assert!(bytes * 50 < whole, "a local edit's record, {bytes} bytes, against the coast's {whole}");
                    local += 1;
                }
            }
            // Replayed on a session that has handed out no id since the map was made: the ids the
            // patches carry raise its allocator past them (`Patch`'s allocator rule).
            let mut session = Bookkeeping::default();
            session.ids.raise_floor(first_free);
            let mut replayed = from.clone();
            for p in &patches {
                let p = Patch::decode(&p.encode(Build::Development).unwrap(), Build::Development).unwrap();
                replayed = p.apply(Some(&replayed), &mut session).unwrap();
                if let Patch::PaintedEdit { append, base, .. } = &p {
                    let runs = match base {
                        fantasymapcraft_format::painted::BaseEdit::Set { runs, .. } => runs.iter().map(|r| r.id).collect(),
                        _ => Vec::new(),
                    };
                    let carried = append.iter().map(Entry::id).chain(runs);
                    assert!(carried.into_iter().all(|id| session.ids.floor() > id.raw()), "the allocator is past the ids a chunk patch carries");
                }
            }
            assert_eq!(replayed.semantic_hash(), to.semantic_hash());
        }
    }
    assert!(edits >= 16 && local >= 8, "{edits} chunk patches, {local} of local edits");
}

/// The one change no delta is found for near what changed: an unchanged hole moved between two
/// polygons whose outer rings did not change (no ring's content changed, so the reading that
/// finds deltas local to the change cannot see the move). The builder gives no patch and `diff`
/// falls back to writing the object whole (`ObjectReplace`), both ways, and that patch replays
/// to the target: invariant 10 holds only where a delta is found.
#[test]
fn a_moved_unchanged_hole_falls_back_to_writing_the_object_whole() {
    use fantasymapcraft_base::Limits;
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerInterval, OwnerSpan, Painted, PolygonEntry};
    use fantasymapcraft_doc::{ObjectContent, PaintedKind, Payload};
    use fantasymapcraft_format::{diff, painted_patch};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let square =
        |x: i64, y: i64, s: i64| Ring::new([(x, y), (x + s, y), (x + s, y + s), (x, y + s)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let (a, c, hole) = (square(0, 0, 1 << 20), square(4 << 20, 0, 1 << 20), square(1 << 16, 1 << 16, 1 << 12));
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let entry_id = bk.ids.allocate().unwrap();
    let spans = |region: &MultiPolygon| {
        region
            .rings()
            .map(|r| {
                r.points()
                    .iter()
                    .enumerate()
                    .map(|(i, &from)| OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry_id), segment: i as u32, t: [0.0, 1.0] } })
                    .collect()
            })
            .collect()
    };
    let first = MultiPolygon::new([Polygon::new(a.clone(), [hole.clone()]), Polygon::new(c.clone(), [])]);
    let second = MultiPolygon::new([Polygon::new(a, []), Polygon::new(c, [hole])]);
    let older = Outline::new(first.clone(), spans(&first)).unwrap();
    let second_spans = spans(&second);
    let newer = Outline::new_sharing(second, second_spans, &older).unwrap();
    assert!(older != newer, "the hole's polygon changed");
    let entry = Entry::polygon(PolygonEntry {
        id: entry_id,
        brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
        seed: Seed(9),
        mode: Mode::Add,
        body: first,
        tips: None,
    })
    .unwrap();
    let before = Painted { base: None, entries: vec![entry], outline: older };
    let (map, id) = map
        .with_new_object(
            CoreKind::WorldLand,
            None,
            ObjectContent::new("Land", Payload::Painted { kind: PaintedKind::Region, painted: before.clone() }),
            &mut bk,
        )
        .unwrap();
    let mut after = before.clone();
    after.outline = newer;
    assert!(painted_patch(id, &before, &after, &mut DeltaWork::default()).is_none(), "no delta for a moved unchanged hole");
    assert!(painted_patch(id, &after, &before, &mut DeltaWork::default()).is_none(), "and none back");
    let mut moved_content = map.object(id).unwrap().content().clone();
    moved_content.payload = Payload::Painted { kind: PaintedKind::Region, painted: after };
    let moved = map.with_object(id, moved_content, &mut bk).unwrap();
    for (from, to) in [(&map, &moved), (&moved, &map)] {
        let patches = diff(from, to).unwrap();
        let whole: Vec<&Patch> =
            patches.iter().filter(|p| matches!(p, Patch::ObjectReplace { id: p, .. } | Patch::ObjectRestore { id: p, .. } if *p == id)).collect();
        assert_eq!(whole.len(), 1, "the fallback writes the object whole, once: {patches:?}");
        assert!(
            matches!(whole[0], Patch::ObjectReplace { content, .. } if content == to.object(id).unwrap().content()),
            "whole, with the target's content: {patches:?}"
        );
        assert!(
            !patches
                .iter()
                .any(|p| matches!(p, Patch::PaintedEdit { id: p, .. } | Patch::StackEntryEdit { id: p, .. } | Patch::StackSettle { id: p, .. } if *p == id)),
            "no chunk patch where no delta was found: {patches:?}"
        );
        let mut replayed = from.clone();
        for p in &patches {
            replayed = p.apply(Some(&replayed), &mut bk.clone()).unwrap();
        }
        assert_eq!(replayed.semantic_hash(), to.semantic_hash(), "the whole-object patch replays to the target");
    }
}

/// The chunk patches of the frozen fixture, made here: a 1,200-vertex coast (`m[0]`) given a stroke
/// (a new entry and a notch, base kept), a base set (a small square owned by its one run), the base
/// cleared, a stroke under a derived entry id with its spans owned by it (as a patch re-keyed at
/// commit carries it), and the undo of that stroke (written whole and in parts of 4 KiB by the
/// test). The maps `m[0..=5]` (the undo gives `m[3]` again as `m[5]`) and the five patches.
fn chunk_patches() -> (Vec<Map>, Vec<Patch>) {
    use fantasymapcraft_base::{CommandId, ObjectId, Seed};
    use fantasymapcraft_brush_model::outline::{DeltaWork, OwnerInterval};
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let n = 1_200;
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, coast) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, n), &mut bk).unwrap();
    let painted = |m: &Map| match m.object(coast).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let set = |m: &Map, p: Painted, bk: &mut Bookkeeping| {
        let mut c = m.object(coast).unwrap().content().clone();
        let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = p;
        m.with_object(coast, c, bk).unwrap()
    };
    let square = MultiPolygon::new([Polygon::new(
        Ring::new([(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap(),
        [],
    )]);
    let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
    let fill =
        |id: ObjectId| Entry::polygon(PolygonEntry { id, brush: brush.clone(), seed: Seed(1), mode: Mode::Add, body: square.clone(), tips: None }).unwrap();
    let owned_by = |owner: Owner| {
        let spans = square
            .rings()
            .map(|r| {
                r.points()
                    .iter()
                    .enumerate()
                    .map(|(i, &from)| OwnerSpan { from, interval: OwnerInterval { owner, segment: i as u32, t: [0.0, 1.0] } })
                    .collect()
            })
            .collect();
        Outline::new(square.clone(), spans).unwrap()
    };

    let mut maps = vec![map.clone()];
    let p0 = painted(&map);
    let stroke = fill(bk.ids.allocate().unwrap());
    let mut p1 = p0.clone();
    p1.entries.push(stroke.clone());
    p1.outline = coast_version(n, Some((600, 2_000)), Some(&p0.outline), Owner::Entry(stroke.id()));
    maps.push(set(&map, p1.clone(), &mut bk));
    let run = bk.ids.allocate().unwrap();
    let mut p2 = p1.clone();
    p2.base = Some(Base {
        outline: owned_by(Owner::BaseRun(run)),
        runs: vec![
            BaseRun::new(BaseRunContent { id: run, brush: brush.clone(), seed: Seed(2), overrides: Default::default(), channels: Vec::new(), settled: None })
                .unwrap(),
        ],
    });
    maps.push(set(&maps[1], p2.clone(), &mut bk));
    let mut p3 = p2.clone();
    p3.base = None;
    maps.push(set(&maps[2], p3.clone(), &mut bk));
    let derived = ObjectId::derived(stroke.id(), CommandId::new(7).unwrap(), 1);
    let mut p4 = p3.clone();
    p4.entries.push(fill(derived));
    p4.outline = coast_version(n, Some((300, 1_500)), Some(&p3.outline), Owner::Entry(derived));
    maps.push(set(&maps[3], p4.clone(), &mut bk));
    maps.push(maps[3].clone());
    let pairs = [(&p0, &p1), (&p1, &p2), (&p2, &p3), (&p3, &p4), (&p4, &p3)];
    let patches: Vec<Patch> = pairs.iter().map(|(a, b)| painted_patch(coast, a, b, &mut DeltaWork::default()).unwrap()).collect();
    (maps, patches)
}

/// The builder's patches as they were written before P1b-M1a (#210): each patch `k`, made against
/// its object in `maps[k]`, binds a new patch by content keys (`painted::fingerprint`); the same
/// patch written before carried the legacy identity (`painted::legacy_fingerprint`, every entry's
/// content), and is otherwise the same. Checks the first, and gives the patches with the second.
fn as_written_before_keys(patches: &[Patch], maps: &[Map]) -> Vec<Patch> {
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted::{fingerprint, legacy_fingerprint};
    patches
        .iter()
        .zip(maps)
        .map(|(p, m)| {
            let stack = |id| match m.object(id).unwrap().payload() {
                Payload::Painted { painted, .. } => painted.clone(),
                _ => unreachable!(),
            };
            match p {
                Patch::PaintedEdit { id, before, .. } | Patch::StackEntryEdit { id, before, .. } | Patch::StackSettle { id, before, .. } => {
                    let old = stack(*id);
                    assert_eq!(*before, fingerprint(&old), "a new patch binds its stack by content keys");
                    assert_ne!(fingerprint(&old), legacy_fingerprint(&old), "the two identities of one stack differ");
                    with_before(p, legacy_fingerprint(&old))
                }
                _ => p.clone(),
            }
        })
        .collect()
}

/// The chunk patches as P1b-D3b wrote them: the four whole patches of [`chunk_patches`], then the
/// undo's parts, each `length u32 LE | bytes`. Made by this crate's own encoder at P1b-D3b (the
/// test below checks the encoder still gives them); our own work, no outside source.
const CHUNK_PATCHES: &[u8] = include_bytes!("fixtures/chunk-patches-d3b.bin");

/// The BLAKE3 of [`CHUNK_PATCHES`], recorded with it: the fixture itself is not edited (a
/// byte-compatibility contract, an exact value like the records patch's digest).
const CHUNK_PATCHES_DIGEST: &str = "c54bf3c2f485c485465ef725661a425fbca5e7ddbf7b6023b51ef986701ade28";

/// `length u32 LE | bytes` records, in order.
fn framed(mut rest: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (len, tail) = rest.split_at(4);
        let (bytes, tail) = tail.split_at(u32::from_le_bytes(len.try_into().unwrap()) as usize);
        out.push(bytes);
        rest = tail;
    }
    out
}

/// The chunk patch is written to journals, so it keeps reading (P1b-D3b; a change to its fields
/// takes a new tag or a version): the frozen chunk patches (a base kept, set and cleared, a derived
/// entry and its spans as a re-keyed patch carries them, an undo in parts) decode from their bytes
/// to the patches the builder gives today (bound as they were written, by the legacy identity:
/// since P1b-M1a a new patch binds by content keys, [`as_written_before_keys`], and applying one
/// checks the legacy identity when the keyed one does not match), the parts assemble to their
/// patch, each replays to its map, and the encoder still writes exactly those bytes and parts.
#[test]
fn the_chunk_patches_keep_their_bytes_and_replay_from_frozen_bytes() {
    let hex: String = fantasymapcraft_base::blake3::Hasher::new().update(CHUNK_PATCHES).finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, CHUNK_PATCHES_DIGEST, "the fixture's bytes");
    let (maps, patches) = chunk_patches();
    let patches = as_written_before_keys(&patches, &maps);
    let Records::Parts(parts) = patches[4].encode_records(Build::Development, 4096).unwrap() else { panic!("the undo is not in parts") };
    let frozen = framed(CHUNK_PATCHES);
    assert_eq!(frozen.len(), 4 + parts.len(), "four whole patches and the undo's parts");
    let mut assembler = Assembler::new();
    let mut assembled = Vec::new();
    for part in &frozen[4..] {
        assembled.extend(assembler.push(part, Build::Development).unwrap());
    }
    assembler.finish().unwrap();
    let decoded: Vec<Patch> = frozen[..4].iter().map(|b| Patch::decode(b, Build::Development).unwrap()).chain(assembled).collect();
    assert_eq!(decoded, patches, "the frozen bytes read as the builder's patches");
    assert!(matches!(&decoded[1], Patch::PaintedEdit { base: fantasymapcraft_format::painted::BaseEdit::Set { .. }, .. }));
    assert!(matches!(&decoded[2], Patch::PaintedEdit { base: fantasymapcraft_format::painted::BaseEdit::Clear, .. }));
    let mut session = Bookkeeping::default();
    let mut replayed = maps[0].clone();
    for (k, p) in decoded.iter().enumerate() {
        replayed = p.apply(Some(&replayed), &mut session).unwrap();
        assert_eq!(replayed.semantic_hash(), maps[k + 1].semantic_hash(), "frozen chunk patch {k} replays to its map");
    }
    for (p, bytes) in patches.iter().zip(&frozen[..4]) {
        assert_eq!(&p.encode(Build::Development).unwrap(), bytes, "{p:?} is written as before");
    }
    assert_eq!(parts.iter().map(Vec::as_slice).collect::<Vec<_>>(), frozen[4..], "the undo is cut into the same parts");
}

/// The stack entry edits (P1b-T3, D128) on a coast with four fills above its own entry: the
/// second fill restyled with its notch in the coast deeper (an entry and the chunks changed), then
/// the third taken out (no entry, the outline kept), then the first, a derived entry, replaced.
fn stack_entry_edits() -> (Vec<Map>, Vec<Patch>, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_base::{CommandId, ObjectId, Seed};
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Owner, Painted, PolygonEntry};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let n = 1_200;
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, coast) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, n), &mut bk).unwrap();
    let set = |m: &Map, p: Painted, bk: &mut Bookkeeping| {
        let mut c = m.object(coast).unwrap().content().clone();
        let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = p;
        m.with_object(coast, c, bk).unwrap()
    };
    let square = MultiPolygon::new([Polygon::new(
        Ring::new([(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap(),
        [],
    )]);
    let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
    let fill = |id: ObjectId, seed: u64| {
        Entry::polygon(PolygonEntry { id, brush: brush.clone(), seed: Seed(seed), mode: Mode::Add, body: square.clone(), tips: None }).unwrap()
    };
    let Payload::Painted { painted: p0, .. } = map.object(coast).unwrap().payload() else { unreachable!() };
    let first = bk.ids.allocate().unwrap();
    let derived = ObjectId::derived(first, CommandId::new(7).unwrap(), 1);
    let mut p1 = p0.clone();
    p1.entries.extend([fill(derived, 1), fill(bk.ids.allocate().unwrap(), 2), fill(bk.ids.allocate().unwrap(), 3), fill(bk.ids.allocate().unwrap(), 4)]);
    p1.outline = coast_version(n, Some((600, 2_000)), Some(&p0.outline), Owner::Entry(p1.entries[2].id()));
    let stacked = set(&map, p1.clone(), &mut bk);
    let mut p2 = p1.clone();
    p2.entries[2] = fill(p1.entries[2].id(), 9);
    p2.outline = coast_version(n, Some((600, 2_500)), Some(&p1.outline), Owner::Entry(p1.entries[2].id()));
    let mut p3 = p2.clone();
    p3.entries.remove(3);
    let mut p4 = p3.clone();
    p4.entries[1] = fill(derived, 5);
    let mut maps = vec![stacked];
    for p in [&p2, &p3, &p4] {
        let next = set(maps.last().unwrap(), p.clone(), &mut bk);
        maps.push(next);
    }
    let patches = [(&p1, &p2), (&p2, &p3), (&p3, &p4)].iter().map(|(a, b)| painted_patch(coast, a, b, &mut DeltaWork::default()).unwrap()).collect();
    (maps, patches, coast)
}

/// The stack entry edits as P1b-T3 wrote them (D128): the three patches of [`stack_entry_edits`],
/// each `length u32 LE | bytes`. Made by this crate's own encoder at P1b-T3 (the test below checks
/// the encoder still gives them); our own work, no outside source.
const STACK_ENTRY_EDITS: &[u8] = include_bytes!("fixtures/stack-entry-edits-t3.bin");

/// The BLAKE3 of [`STACK_ENTRY_EDITS`], recorded with it: the fixture itself is not edited.
const STACK_ENTRY_EDITS_DIGEST: &str = "d3fcf4bf00ae2ec7dcc01fdcb6f893d285d5de6fd74103192af9470b97e5adcc";

/// The stack entry edit is written to journals, so it keeps reading (D128; a change to its fields
/// takes a new tag or a version): the frozen edits (an entry and chunks, a removal with the outline
/// kept, a derived entry replaced) decode from their bytes to the patches the builder gives today
/// (bound as they were written, by the legacy identity: since P1b-M1a a new patch binds by content
/// keys, [`as_written_before_keys`], and applying one checks the legacy identity when the keyed one
/// does not match), each replays to its map, and the encoder still writes exactly those bytes.
#[test]
fn the_stack_entry_edits_keep_their_bytes_and_replay_from_frozen_bytes() {
    let hex: String = fantasymapcraft_base::blake3::Hasher::new().update(STACK_ENTRY_EDITS).finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, STACK_ENTRY_EDITS_DIGEST, "the fixture's bytes");
    let (maps, patches, _) = stack_entry_edits();
    let patches = as_written_before_keys(&patches, &maps);
    let frozen = framed(STACK_ENTRY_EDITS);
    let decoded: Vec<Patch> = frozen.iter().map(|b| Patch::decode(b, Build::Development).unwrap()).collect();
    assert_eq!(decoded, patches, "the frozen bytes read as the builder's patches");
    assert!(
        matches!(
            &decoded[..],
            [
                Patch::StackEntryEdit { index: 2, entry: Some(_), .. },
                Patch::StackEntryEdit { index: 3, entry: None, .. },
                Patch::StackEntryEdit { index: 1, entry: Some(_), .. }
            ]
        ),
        "{decoded:?}"
    );
    let mut session = Bookkeeping::default();
    let mut replayed = maps[0].clone();
    for (k, p) in decoded.iter().enumerate() {
        replayed = p.apply(Some(&replayed), &mut session).unwrap();
        assert_eq!(replayed.semantic_hash(), maps[k + 1].semantic_hash(), "frozen stack entry edit {k} replays to its map");
    }
    for (p, bytes) in patches.iter().zip(&frozen) {
        assert_eq!(&p.encode(Build::Development).unwrap(), bytes, "{p:?} is written as before");
    }
}

/// The inserts of a stack entry edit (P1b-T3, D128, a deletion's undo), on the last map of
/// [`stack_entry_edits`]: the entry its removal took out put back at its index (the outline kept), then a new
/// derived entry put in under the top with its notch in the coast.
fn stack_entry_inserts() -> (Vec<Map>, Vec<Patch>) {
    use fantasymapcraft_base::{CommandId, ObjectId, Seed};
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_brush_model::{Entry, EntryContent, Owner, Painted};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted_patch;
    let (maps, _, coast) = stack_entry_edits();
    let painted = |m: &Map| match m.object(coast).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let (p2, p4) = (painted(&maps[1]), painted(&maps[3]));
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(1 << 20);
    let set = |m: &Map, p: Painted, bk: &mut Bookkeeping| {
        let mut c = m.object(coast).unwrap().content().clone();
        let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = p;
        m.with_object(coast, c, bk).unwrap()
    };
    let mut p5 = p4.clone();
    p5.entries.insert(3, p2.entries[3].clone());
    let derived = ObjectId::derived(p4.entries[2].id(), CommandId::new(8).unwrap(), 2);
    let mut p6 = p5.clone();
    let mut fresh = p5.entries[2].clone();
    {
        let mut changed = fresh.to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.id = derived;
            e.seed = Seed(6);
        }
        fresh = Entry::new(changed).unwrap();
    }
    p6.entries.insert(4, fresh);
    p6.outline = coast_version(1_200, Some((600, 3_000)), Some(&p5.outline), Owner::Entry(derived));
    let mut out = vec![maps[3].clone()];
    for p in [&p5, &p6] {
        let next = set(out.last().unwrap(), p.clone(), &mut bk);
        out.push(next);
    }
    let patches = [(&p4, &p5), (&p5, &p6)].iter().map(|(a, b)| painted_patch(coast, a, b, &mut DeltaWork::default()).unwrap()).collect();
    (out, patches)
}

/// The inserts as P1b-T3 wrote them (D128, the coordinator's reading: a deletion's undo is part of
/// the deep edit): the two patches of [`stack_entry_inserts`], each `length u32 LE | bytes`. Made
/// by this crate's own encoder at P1b-T3; our own work, no outside source. A fixture of its own, so
/// [`STACK_ENTRY_EDITS`] keeps the bytes it had before the insert was added.
const STACK_ENTRY_INSERTS: &[u8] = include_bytes!("fixtures/stack-entry-inserts-t3.bin");

/// The BLAKE3 of [`STACK_ENTRY_INSERTS`], recorded with it: the fixture itself is not edited.
const STACK_ENTRY_INSERTS_DIGEST: &str = "54aa1f96cd32a81d6a26e528250e98eaa2ab0c2edb762a81585df14193085238";

/// The stack entry edit's insert keeps reading (D128): the frozen inserts (an entry put back with
/// the outline kept, a derived entry put in with its chunks) decode from their bytes to the patches
/// the builder gives today (bound as they were written, by the legacy identity: since P1b-M1a a new
/// patch binds by content keys, [`as_written_before_keys`], and applying one checks the legacy
/// identity when the keyed one does not match), each replays to its map, and the encoder still
/// writes those bytes.
#[test]
fn the_stack_entry_inserts_keep_their_bytes_and_replay_from_frozen_bytes() {
    let hex: String = fantasymapcraft_base::blake3::Hasher::new().update(STACK_ENTRY_INSERTS).finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, STACK_ENTRY_INSERTS_DIGEST, "the fixture's bytes");
    let (maps, patches) = stack_entry_inserts();
    let patches = as_written_before_keys(&patches, &maps);
    let frozen = framed(STACK_ENTRY_INSERTS);
    let decoded: Vec<Patch> = frozen.iter().map(|b| Patch::decode(b, Build::Development).unwrap()).collect();
    assert_eq!(decoded, patches, "the frozen bytes read as the builder's patches");
    assert!(
        matches!(&decoded[..], [Patch::StackEntryEdit { index: 3, insert: true, .. }, Patch::StackEntryEdit { index: 4, insert: true, .. }]),
        "{decoded:?}"
    );
    let mut session = Bookkeeping::default();
    let mut replayed = maps[0].clone();
    for (k, p) in decoded.iter().enumerate() {
        replayed = p.apply(Some(&replayed), &mut session).unwrap();
        assert_eq!(replayed.semantic_hash(), maps[k + 1].semantic_hash(), "frozen insert {k} replays to its map");
    }
    for (p, bytes) in patches.iter().zip(&frozen) {
        assert_eq!(&p.encode(Build::Development).unwrap(), bytes, "{p:?} is written as before");
    }
}

/// A chunk patch is bound to the version of its object it was made against (review of PR D3b,
/// P2-1): a patch that changes polygon A of an object of polygons A and B, applied to another valid
/// version with the same entries and ring indexes but another B, or with another retained stack,
/// is refused by name (`BaseMismatch`), never spliced into it; applied to its own version it gives
/// the version it was made for.
#[test]
fn a_chunk_patch_applied_to_another_version_of_its_object_is_refused() {
    use fantasymapcraft_brush_model::outline::{DeltaWork, OwnerInterval};
    use fantasymapcraft_brush_model::{Entry, EntryContent, Outline, Owner, OwnerSpan, Painted};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let limits = fantasymapcraft_base::Limits::default();
    let square = |x: i64, y: i64, s: i64| Ring::new([(x, y), (x + s, y), (x + s, y + s), (x, y + s)].map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap();
    let notched = |x: i64, y: i64, s: i64| {
        Ring::new([(x, y), (x + s, y), (x + s, y + s), (x + s / 2, y + s / 2), (x, y + s)].map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap()
    };
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, crate::land(&mut bk, 0, 4096), &mut bk).unwrap();
    let painted = match map.object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let owner = Owner::Entry(painted.entries[0].id());
    let outline = |region: MultiPolygon, like: Option<&Outline>| {
        let spans = region
            .rings()
            .map(|r| r.points().iter().map(|&from| OwnerSpan { from, interval: OwnerInterval { owner, segment: 0, t: [0.0, 1.0] } }).collect())
            .collect();
        match like {
            Some(o) => Outline::new_sharing(region, spans, o).unwrap(),
            None => Outline::new(region, spans).unwrap(),
        }
    };
    let with = |outline: Outline| Painted { outline, ..painted.clone() };
    let set = |p: &Painted, bk: &mut Bookkeeping| {
        let mut c = map.object(id).unwrap().content().clone();
        c.payload = Payload::Painted { kind: fantasymapcraft_doc::PaintedKind::Region, painted: p.clone() };
        map.with_object(id, c, bk).unwrap()
    };
    // A and B; A notched; and the other version, B grown, the same rings at the same indexes.
    let v0 = with(outline(MultiPolygon::new([Polygon::new(square(0, 0, 4096), []), Polygon::new(square(1 << 16, 0, 4096), [])]), None));
    let v1 = with(outline(MultiPolygon::new([Polygon::new(notched(0, 0, 4096), []), Polygon::new(square(1 << 16, 0, 4096), [])]), Some(&v0.outline)));
    let other = with(outline(MultiPolygon::new([Polygon::new(square(0, 0, 4096), []), Polygon::new(square(1 << 16, 0, 8192), [])]), Some(&v0.outline)));
    let patch = painted_patch(id, &v0, &v1, &mut DeltaWork::default()).unwrap();
    assert!(matches!(patch, Patch::PaintedEdit { .. }), "{patch:?}");
    let (m0, m1, m_other) = (set(&v0, &mut bk), set(&v1, &mut bk), set(&other, &mut bk));
    assert_eq!(patch.apply(Some(&m0), &mut bk.clone()).unwrap().semantic_hash(), m1.semantic_hash(), "on its own version");
    assert_eq!(patch.apply(Some(&m_other), &mut bk.clone()).unwrap_err(), FormatError::BaseMismatch { id }, "another B");
    // Another retained stack: the same outline, its entry with another seed.
    let mut reseeded = v0.clone();
    {
        let mut changed = reseeded.entries[0].to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.seed = fantasymapcraft_base::Seed(77);
        }
        reseeded.entries[0] = Entry::new(changed).unwrap();
    }
    let m_reseeded = set(&reseeded, &mut bk);
    assert_eq!(patch.apply(Some(&m_reseeded), &mut bk.clone()).unwrap_err(), FormatError::BaseMismatch { id }, "another stack");
    // Refused as read back from its bytes too.
    let read = Patch::decode(&patch.encode(Build::Development).unwrap(), Build::Development).unwrap();
    assert_eq!(read.apply(Some(&m_other), &mut bk.clone()).unwrap_err(), FormatError::BaseMismatch { id });
    // P1b-M1a (decision 3): bound by either identity, the keyed one a new patch carries or the
    // legacy one a patch written before carries, it applies to its own version only, and either
    // identity of another version is refused on this one. The legacy identity is read only when
    // the keyed one does not match.
    use fantasymapcraft_format::painted::{BindWork, binds, fingerprint, legacy_fingerprint};
    let legacy = with_before(&patch, legacy_fingerprint(&v0));
    assert_eq!(legacy.apply(Some(&m0), &mut bk.clone()).unwrap().semantic_hash(), m1.semantic_hash(), "legacy: on its own version");
    for (what, m) in [("another B", &m_other), ("another stack", &m_reseeded)] {
        assert_eq!(legacy.apply(Some(m), &mut bk.clone()).unwrap_err(), FormatError::BaseMismatch { id }, "legacy: {what}");
    }
    for (what, before) in [("keyed", fingerprint(&reseeded)), ("legacy", legacy_fingerprint(&reseeded)), ("keyed", fingerprint(&other))] {
        assert_eq!(with_before(&patch, before).apply(Some(&m0), &mut bk.clone()).unwrap_err(), FormatError::BaseMismatch { id }, "{what}: another's");
    }
    let mut work = BindWork::default();
    assert!(binds(&v0, fingerprint(&v0), &mut work) && !work.legacy, "the keyed identity binds without the legacy one");
    let mut work = BindWork::default();
    assert!(binds(&v0, legacy_fingerprint(&v0), &mut work) && work.legacy, "the legacy identity binds after the keyed one");
}

/// Plan P1b §5's counter for a patch's binding (P1b-M1a, #210): the bytes hashed to check the
/// `before` of a chunk patch (a fill appended with its notch in the coast) against its stack are
/// flat across coasts of 15k, 60k and 250k vertices, whose own fill is the stack's first entry
/// (each at most 1.25 times the smallest plus 64), and building it hashes the same (it computes the
/// same identity once); the legacy identity, which reads every body, grows with the coast, so the
/// counter sees a body read. The patch still applies.
#[test]
fn the_bytes_a_patch_hashes_to_bind_its_stack_do_not_grow_with_the_coast() {
    use fantasymapcraft_base::{ObjectId, Seed};
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Owner, PolygonEntry};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted::{BindWork, binds, legacy_fingerprint};
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let square = MultiPolygon::new([Polygon::new(
        Ring::new([(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap(),
        [],
    )]);
    let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
    let fill =
        |id: ObjectId| Entry::polygon(PolygonEntry { id, brush: brush.clone(), seed: Seed(1), mode: Mode::Add, body: square.clone(), tips: None }).unwrap();
    let mut keyed = Vec::new();
    let mut read_bodies = Vec::new();
    for n in [15_000, 60_000, 250_000] {
        let mut bk = Bookkeeping::default();
        let map = crate::world(&mut bk);
        let (map, coast) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, n), &mut bk).unwrap();
        let Payload::Painted { painted: p0, .. } = map.object(coast).unwrap().payload() else { unreachable!() };
        let stroke = fill(bk.ids.allocate().unwrap());
        let mut p1 = p0.clone();
        p1.entries.push(stroke.clone());
        p1.outline = coast_version(n, Some((n / 2, 2_000)), Some(&p0.outline), Owner::Entry(stroke.id()));
        let patch = painted_patch(coast, p0, &p1, &mut DeltaWork::default()).unwrap();
        let Patch::PaintedEdit { before, .. } = &patch else { panic!("not a chunk patch: {patch:?}") };
        let mut work = BindWork::default();
        assert!(binds(p0, *before, &mut work) && !work.legacy, "{n}: bound by its keys");
        keyed.push(work.hashed);
        let mut work = BindWork::default();
        assert!(binds(p0, legacy_fingerprint(p0), &mut work) && work.legacy, "{n}: the legacy identity binds too");
        read_bodies.push(work.hashed);
        assert!(patch.apply(Some(&map), &mut bk.clone()).is_ok(), "{n}: the patch applies");
    }
    let least = *keyed.iter().min().unwrap();
    for (n, k) in [15_000, 60_000, 250_000].iter().zip(&keyed) {
        assert!(*k as f64 <= 1.25 * least as f64 + 64.0, "{n}: {k} bytes hashed to bind against {least} ({keyed:?})");
    }
    assert!(read_bodies[2] > 4 * read_bodies[0], "the legacy identity reads the coast's body: {read_bodies:?}");
}

/// `p` with its `before` (the identity of the stack it was made against) set to `before`.
fn with_before(p: &Patch, before: u64) -> Patch {
    let mut p = p.clone();
    match &mut p {
        Patch::PaintedEdit { before: b, .. } | Patch::StackEntryEdit { before: b, .. } | Patch::StackSettle { before: b, .. } => *b = before,
        other => panic!("no `before` in {other:?}"),
    }
    p
}

/// A compact edit cannot describe a vast outline (review of PR D3b, P2-2): a chunk patch of a few
/// kilobytes replacing a 250,000-vertex coast with 1,000 references to all of it (250 million
/// vertices) is refused by name for the outline's vertex cap before anything is built, reading a
/// few tree nodes (bounded work, counted); and two references that overlap, within the cap, are
/// refused by name too, as an old vertex carried twice.
#[test]
fn a_compact_edit_describing_a_vast_outline_is_refused_before_it_is_built() {
    use fantasymapcraft_brush_model::outline::{FindWork, Home, OutlineEdit, Piece, RingEdit};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted::{BaseEdit, ChunkEdit, fingerprint};
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, 250_000), &mut bk).unwrap();
    let painted = match map.object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let n = painted.outline.vertex_count();
    let edit = |pieces: Vec<Piece>| OutlineEdit { removed: vec![], rings: vec![RingEdit { replaces: Some(0), home: Home::Outer, pieces }], moved: vec![] };
    let patch = |e: &OutlineEdit| Patch::PaintedEdit {
        id,
        before: fingerprint(&painted),
        keep: 1,
        append: vec![],
        outline: ChunkEdit(e.clone()),
        base: BaseEdit::Keep,
    };
    let message = |e: &FormatError| fantasymapcraft_base::Explain::message(e).english();

    let vast = edit(vec![Piece::Old { ring: 0, from: 0, len: n }; 1000]);
    let bytes = patch(&vast).encode(Build::Development).unwrap();
    assert!(bytes.len() < 64 * 1024, "a compact patch: {} bytes", bytes.len());
    let read = Patch::decode(&bytes, Build::Development).unwrap();
    let e = read.apply(Some(&map), &mut bk.clone()).unwrap_err();
    assert!(message(&e).contains("outline vertices"), "{e:?}");
    let mut work = FindWork::default();
    assert!(painted.outline.preflight(&vast, &mut work).is_err());
    assert!(work.total() < 500, "the check reads what the edit names, not what it describes: {work:?}");

    let twice = edit(vec![Piece::Old { ring: 0, from: 0, len: n / 2 + 10 }, Piece::Old { ring: 0, from: n / 2, len: n / 2 }]);
    let e = patch(&twice).apply(Some(&map), &mut bk.clone()).unwrap_err();
    assert!(message(&e).contains("outline edit pieces"), "{e:?}");
    let mut work = FindWork::default();
    assert!(painted.outline.preflight(&twice, &mut work).is_err());
    assert!(work.total() < 2_000, "{work:?}");
}

/// The base a chunk patch is bound to covers the complete content of every retained entry and
/// base run (round 2 of the review of PR D3b, P2-1): with the outline, ids and counts unchanged,
/// a base whose retained polygon fill has other coordinates, whose retained ribbon has another knot,
/// other overrides or another head field (draw scale, lattice pitch, Hand or brush version), or
/// whose base run has another channel sample or other overrides, refuses the
/// patch (`BaseMismatch`); the patch applies to its own base.
#[test]
fn a_chunk_patch_is_refused_on_a_base_whose_retained_content_differs() {
    use fantasymapcraft_brush_model::outline::{DeltaWork, OwnerInterval};

    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Channel, Entry, EntryContent, Outline, Owner, OwnerSpan, Painted};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let n = 1_200;
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, n), &mut bk).unwrap();
    let mut v0 = match map.object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    // A retained ribbon, and a base whose one run owns a small square of its own, with a channel.
    v0.entries.push(crate::ribbon(&mut bk, 500));
    let run = bk.ids.allocate().unwrap();
    let square = MultiPolygon::new([Polygon::new(
        Ring::new([(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap(),
        [],
    )]);
    let spans = square
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .enumerate()
                .map(|(i, &from)| OwnerSpan { from, interval: OwnerInterval { owner: Owner::BaseRun(run), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let channel = Channel { output: fantasymapcraft_brush_model::painted::RunOutput::Roughness, samples: vec![[0.0, 0.25], [1.0, 0.75]] };
    v0.base = Some(Base {
        outline: Outline::new(square, spans).unwrap(),
        runs: vec![
            BaseRun::new(BaseRunContent {
                id: run,
                brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                seed: fantasymapcraft_base::Seed(4),
                overrides: Default::default(),
                channels: vec![channel],
                settled: None,
            })
            .unwrap(),
        ],
    });
    let stroke_owner = Owner::Entry(v0.entries[0].id());
    let v1 = Painted { outline: coast_version(n, Some((600, 2_000)), Some(&v0.outline), stroke_owner), ..v0.clone() };
    let patch = painted_patch(id, &v0, &v1, &mut DeltaWork::default()).unwrap();
    assert!(matches!(patch, Patch::PaintedEdit { keep: 2, .. }), "the fill and the ribbon retained: {patch:?}");
    let set = |p: &Painted, bk: &mut Bookkeeping| {
        let mut c = map.object(id).unwrap().content().clone();
        c.payload = Payload::Painted { kind: fantasymapcraft_doc::PaintedKind::Region, painted: p.clone() };
        map.with_object(id, c, bk).unwrap()
    };
    assert_eq!(patch.apply(Some(&set(&v0, &mut bk)), &mut bk.clone()).unwrap().semantic_hash(), set(&v1, &mut bk).semantic_hash(), "on its own base");

    let mut variants: Vec<(&str, Painted)> = Vec::new();
    // The fill's body moved by one quantum: the same vertex count, the outline as it was.
    let mut moved = v0.clone();
    {
        let mut changed = moved.entries[0].to_content();
        if let EntryContent::Polygon(fill) = &mut changed {
            let polygons = fill.body.polygons().iter().map(|p| {
                let shift = |r: &Ring| Ring::new(r.points().iter().map(|q| GridPoint::new(q.x + 1, q.y)), &fantasymapcraft_base::Limits::default()).unwrap();
                Polygon::new(shift(p.outer()), p.holes().iter().map(shift))
            });
            fill.body = MultiPolygon::new(polygons.collect::<Vec<_>>());
        }
        moved.entries[0] = Entry::new(changed).unwrap();
    }
    variants.push(("the fill's coordinates", moved));
    let mut knot = v0.clone();
    {
        let mut changed = knot.entries[1].to_content();
        if let EntryContent::Ribbon(r) = &mut changed {
            r.parts[0].knots[1].x += 1;
        }
        knot.entries[1] = Entry::new(changed).unwrap();
    }
    variants.push(("a ribbon's knot", knot));
    let mut overrides = v0.clone();
    {
        let mut changed = overrides.entries[1].to_content();
        if let EntryContent::Ribbon(r) = &mut changed {
            r.overrides.size_scale = Some(2.0);
        }
        overrides.entries[1] = Entry::new(changed).unwrap();
    }
    variants.push(("a ribbon's overrides", overrides));
    // The ribbon's head fields, each alone.
    for (what, change) in [
        ("a ribbon's draw scale", (|r: &mut fantasymapcraft_brush_model::Ribbon| r.draw_scale = 0.75) as fn(&mut fantasymapcraft_brush_model::Ribbon)),
        ("a ribbon's lattice pitch", |r| r.lattice_pitch += 1),
        ("a ribbon's Hand version", |r| r.hand_version += 1),
        ("a ribbon's brush version", |r| r.brush.version += 1),
    ] {
        let mut head = v0.clone();
        {
            let mut changed = head.entries[1].to_content();
            if let EntryContent::Ribbon(r) = &mut changed {
                change(r);
            }
            head.entries[1] = Entry::new(changed).unwrap();
        }
        variants.push((what, head));
    }
    let mut sample = v0.clone();
    let runs = &mut sample.base.as_mut().unwrap().runs;
    let mut run = runs[0].to_content();
    run.channels[0].samples[1][1] = 0.5;
    runs[0] = BaseRun::new(run).unwrap();
    variants.push(("a base run's channel sample", sample));
    let mut run_overrides = v0.clone();
    let runs = &mut run_overrides.base.as_mut().unwrap().runs;
    let mut run = runs[0].to_content();
    run.overrides.roughness = Some(0.5);
    runs[0] = BaseRun::new(run).unwrap();
    variants.push(("a base run's overrides", run_overrides));
    // What a run settling made keeps (P1b-O6) is part of the identity too.
    let mut run_settled = v0.clone();
    let runs = &mut run_settled.base.as_mut().unwrap().runs;
    let mut run = runs[0].to_content();
    run.settled = Some(fantasymapcraft_brush_model::SettledRun { draw_scale: Some(1.0), segments: 4, tips: None });
    runs[0] = BaseRun::new(run).unwrap();
    variants.push(("a base run's settled", run_settled));
    for (what, other) in variants {
        assert_eq!(other.outline.ring_tree().key(), v0.outline.ring_tree().key(), "{what}: the outline as it was");
        let m = set(&other, &mut bk);
        assert_eq!(patch.apply(Some(&m), &mut bk.clone()).unwrap_err(), FormatError::BaseMismatch { id }, "{what}");
    }
}

/// P1b-O6, review round 1: a chunk patch that sets a base whose settled run's base coast names a
/// segment past the count the run recorded (coast a later entry may hide) is refused when applied,
/// also after it is written and read back; with the count the coast needs, it applies.
#[test]
fn a_chunk_patch_setting_a_settled_run_past_its_segment_count_is_refused() {
    use fantasymapcraft_brush_model::outline::{DeltaWork, OwnerInterval};
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Outline, Owner, OwnerSpan, Painted, SettledRun};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let n = 1_200;
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, n), &mut bk).unwrap();
    let v0 = match map.object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    // A base far from the coast, hidden by nothing in the outline: its own square, edges 0 to 3.
    let run = bk.ids.allocate().unwrap();
    let square = MultiPolygon::new([Polygon::new(
        Ring::new([(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap(),
        [],
    )]);
    let spans: Vec<Vec<OwnerSpan>> = square
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .enumerate()
                .map(|(i, &from)| OwnerSpan { from, interval: OwnerInterval { owner: Owner::BaseRun(run), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let with_base = |segments: u64| Painted {
        base: Some(Base {
            outline: Outline::new(square.clone(), spans.clone()).unwrap(),
            runs: vec![
                BaseRun::new(BaseRunContent {
                    id: run,
                    brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                    seed: fantasymapcraft_base::Seed(4),
                    overrides: Default::default(),
                    channels: Vec::new(),
                    settled: Some(SettledRun { draw_scale: None, segments, tips: None }),
                })
                .unwrap(),
            ],
        }),
        ..v0.clone()
    };
    let at = map.clone();
    for (segments, ok) in [(4, true), (3, false)] {
        let patch = painted_patch(id, &v0, &with_base(segments), &mut DeltaWork::default()).unwrap();
        assert!(matches!(patch, Patch::PaintedEdit { .. }), "{patch:?}");
        let applied = patch.apply(Some(&at), &mut bk.clone());
        assert_eq!(applied.is_ok(), ok, "{segments} segments, applied: {applied:?}");
        // Read back from its bytes (the base's outline is an edit, checked when it is spliced), it
        // is refused alike when applied.
        let read = Patch::decode(&patch.encode(Build::Development).unwrap(), Build::Development).unwrap();
        let applied = read.apply(Some(&at), &mut bk.clone());
        assert_eq!(applied.is_ok(), ok, "{segments} segments, read and applied: {applied:?}");
    }
}

#[test]
fn json_patch_floats_round_trip_bit_for_bit() {
    // Test builds can mask a missing feature while any dev-dependency enables it:
    // `cargo xtask json-floats` is the real guard for shipped app builds.
    let mut state = 0x83d2_a764_19be_520fu64;
    let mut values = vec![0.0, -0.0, f64::MIN_POSITIVE, 1.0];
    for bits in 1..=256 {
        values.push(f64::from_bits(bits));
    }
    for offset in 0..256 {
        values.push(f64::from_bits(1.0f64.to_bits() - offset));
    }
    for _ in 0..10_000 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        values.push((state >> 11) as f64 / ((1u64 << 53) as f64));
        let arbitrary = f64::from_bits(state);
        if (0.0..=1.0).contains(&arbitrary) {
            values.push(arbitrary);
        }
    }
    let mut bk = Bookkeeping::default();
    for value in values {
        let mut sheet = paper(&mut bk);
        sheet.params.age = value;
        let patch = Patch::Paper { sheet: Some(sheet) };
        let bytes = patch.encode(Build::Development).unwrap();
        let Patch::Paper { sheet: Some(decoded) } = Patch::decode(&bytes, Build::Development).unwrap() else { panic!("paper patch changed kind") };
        assert_eq!(decoded.params.age.to_bits(), value.to_bits(), "{value:?}");
    }
}

/// Junctions are additive (R5 LI5a): the patches of lines an earlier build wrote (a river, a road
/// that joins it, and the other R5 payloads, each inserted, replaced and restored) encode to the
/// bytes they did then, recorded before junctions were added (an exact value, as above).
#[test]
fn line_patches_written_before_junctions_keep_their_bytes() {
    use fantasymapcraft_base::ObjectId;
    let id = |n| ObjectId::from_raw(n).unwrap();
    use fantasymapcraft_doc::{Line, LineEnd, LineShape, ObjectContent, Payload, RouteClass, RouteStyle};
    let road = Line {
        shape: LineShape::Route { class: RouteClass::Road, style: RouteStyle { casing_mu: 1.6, fill_mu: 1.0, dash: None }, curve: None },
        steps: vec![fantasymapcraft_geom::GridPoint::new(0, 0), fantasymapcraft_geom::GridPoint::new(4096, 1024)],
        seed: Seed(5),
        ends: [LineEnd::Joins(id(41)), LineEnd::Free],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    let road = (CoreKind::WorldPlaces, ObjectContent::new("Road", Payload::Line(road)));
    let mut patches = Vec::new();
    // A biome is newer than these bytes.
    let old = crate::lines_and_labels(id(3)).into_iter().filter(|(_, c)| !matches!(c.payload, Payload::Biome(_)));
    for (core, content) in old.chain([road]) {
        patches.push(Patch::ObjectInsert { core, layer: None, id: id(40), content: content.clone() });
        patches.push(Patch::ObjectReplace { id: id(40), content: content.clone() });
        patches.push(Patch::ObjectRestore { layer: LayerId(id(5)), index: 0, id: id(40), content });
    }
    let mut h = fantasymapcraft_base::blake3::Hasher::new();
    for p in &patches {
        let bytes = p.encode(Build::Development).unwrap();
        assert_eq!(&Patch::decode(&bytes, Build::Development).unwrap().encode(Build::Development).unwrap(), &bytes, "{p:?} writes back to its bytes");
        h.update(&bytes);
    }
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "5180cca81fc2bd55b9b71a18a0040b175996df9bbb0fc599d46590484352968d");
}

/// R5 LI5a: a patch whose road names a junction (or joins an object) raises the allocator past that
/// id, as `doc`'s reading does, so a replay never hands it out again, even if its object is gone.
#[test]
fn a_patch_naming_a_junction_raises_the_allocator_past_it() {
    use fantasymapcraft_base::ObjectId;
    use fantasymapcraft_doc::{Line, LineEnd, LineShape, ObjectContent, Payload, RouteClass, RouteStyle, StepJunction};
    let mut bk = Bookkeeping::default();
    let map = Map::new(meta(MapKind::World), &mut bk).unwrap();
    let (far, farther) = (ObjectId::from_raw(bk.ids.floor() + 500).unwrap(), ObjectId::from_raw(bk.ids.floor() + 900).unwrap());
    let road = |junctions: Vec<StepJunction>, end: LineEnd| {
        let line = Line {
            shape: LineShape::Route { class: RouteClass::Road, style: RouteStyle { casing_mu: 1.6, fill_mu: 1.0, dash: None }, curve: None },
            steps: vec![fantasymapcraft_geom::GridPoint::new(0, 0), fantasymapcraft_geom::GridPoint::new(4096, 0)],
            seed: Seed(5),
            ends: [end, LineEnd::Free],
            junctions,
            houses: None,
            bridges: None,
        };
        ObjectContent::new("Road", Payload::Line(line))
    };
    let id = fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor()).unwrap();
    let insert = Patch::ObjectInsert { core: CoreKind::WorldPlaces, layer: None, id, content: road(vec![StepJunction { step: 0, node: far }], LineEnd::Free) };
    let map = insert.apply(Some(&map), &mut bk).unwrap();
    assert!(bk.ids.floor() > far.raw(), "past the junction an inserted road names");
    let replace = Patch::ObjectReplace { id, content: road(Vec::new(), LineEnd::Joins(farther)) };
    replace.apply(Some(&map), &mut bk).unwrap();
    assert!(bk.ids.floor() > farther.raw(), "past the object a replaced road's end joins");
}

/// P1b-T3 (D128): a deep edit's record, `StackEntryEdit`. One entry below the top replaced (the
/// same id), taken out or put in (a removal's undo), the base unchanged, is written as that entry
/// alone and the outline's changed chunks, never the entries above it; it encodes and decodes to
/// itself, applies to the stack it was made against giving the new one, and is what `diff` writes
/// for the undo and the redo. Refused: applied to another version of the object, at the top entry
/// or past it, with an entry of another id, and an insert past the top, of an id the stack holds or
/// of no entry. Every other change keeps its patch (an append, an edit of the top, two entries).
/// A build without the variant refuses its tag by name, as every build refuses a tag it does not
/// know.
#[test]
fn a_stack_entry_edit_writes_one_entry_below_the_top_and_nothing_above_it() {
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, EntryContent, Mode, Painted, PolygonEntry};
    use fantasymapcraft_doc::{ObjectContent, Payload};
    use fantasymapcraft_format::{diff, painted_patch};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, id) = map.with_new_object(CoreKind::WorldLand, None, coast(&mut bk, 3_000), &mut bk).unwrap();
    let painted = |m: &Map| match m.object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let set = |m: &Map, p: &Painted, bk: &mut Bookkeeping| {
        let mut c: ObjectContent = m.object(id).unwrap().content().clone();
        let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = p.clone();
        m.with_object(id, c, bk).unwrap()
    };
    // Twenty fills above the coast's own, each with a body of many vertices: the stack above an edit.
    let mut p = painted(&map);
    for k in 0..20i64 {
        let ring = Ring::new(
            (0..64i64).map(|i| GridPoint::new(1_000 * k + i * 7, 200_000 + (i % 2) * 50)).chain([GridPoint::new(1_000 * k + 500, 210_000)]),
            &fantasymapcraft_base::Limits::default(),
        )
        .unwrap();
        p.entries.push(
            Entry::polygon(PolygonEntry {
                id: bk.ids.allocate().unwrap(),
                brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                seed: Seed(k as u64),
                mode: Mode::Add,
                body: MultiPolygon::new([Polygon::new(ring, [])]),
                tips: None,
            })
            .unwrap(),
        );
    }
    let stacked = set(&map, &p, &mut bk);
    let suffix: usize = p.entries[2..].iter().map(|e| serde_json::to_vec(e).unwrap().len()).sum();
    // Entry 1 restyled (a new seed), entry 2 taken out, a new entry put in at 2.
    let mut restyled = p.clone();
    {
        let mut changed = restyled.entries[1].to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.seed = Seed(99);
        }
        restyled.entries[1] = Entry::new(changed).unwrap();
    }
    let mut removed = p.clone();
    removed.entries.remove(2);
    let mut newcomer = p.entries[1].clone();
    {
        let mut changed = newcomer.to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.id = bk.ids.allocate().unwrap();
            e.seed = Seed(55);
        }
        newcomer = Entry::new(changed).unwrap();
    }
    let mut inserted = p.clone();
    inserted.entries.insert(2, newcomer.clone());
    for (name, new, index) in [("restyled", &restyled, 1u32), ("removed", &removed, 2), ("inserted", &inserted, 2)] {
        let after = set(&stacked, new, &mut bk);
        let patch = painted_patch(id, &p, new, &mut DeltaWork::default()).unwrap();
        let Patch::StackEntryEdit { index: at, entry, insert, .. } = &patch else { panic!("{name}: {patch:?}") };
        assert_eq!(*at, index, "{name}");
        assert_eq!(entry.is_some(), name != "removed", "{name}");
        assert_eq!(*insert, name == "inserted", "{name}");
        let bytes = patch.encode(Build::Development).unwrap();
        assert!(bytes.len() * 4 < suffix, "{name}: {} bytes, against {suffix} of the entries above it", bytes.len());
        assert_eq!(Patch::decode(&bytes, Build::Development).unwrap(), patch, "{name}: round trip");
        let applied = patch.apply(Some(&stacked), &mut bk.clone()).unwrap();
        assert!(painted(&applied) == *new, "{name}: applied, not the new stack");
        // The world's locked core is unlocked around the edit; the coast's own patch is this one.
        let ours = |patches: Vec<Patch>| patches.into_iter().filter(|q| !matches!(q, Patch::Locked { .. })).collect::<Vec<_>>();
        assert_eq!(ours(diff(&stacked, &after).unwrap()), vec![patch.clone()], "{name}: diff's patch (redo)");
        // A restyle's undo replaces the entry back, a removal's puts it back (an insert), an
        // insert's takes it out: each one entry, never the entries above it.
        let undo = ours(diff(&after, &stacked).unwrap());
        let back = match name {
            "restyled" => matches!(undo.as_slice(), [Patch::StackEntryEdit { index: 1, entry: Some(_), insert: false, .. }]),
            "removed" => matches!(undo.as_slice(), [Patch::StackEntryEdit { index: 2, entry: Some(e), insert: true, .. }] if *e == p.entries[2]),
            _ => matches!(undo.as_slice(), [Patch::StackEntryEdit { index: 2, entry: None, insert: false, .. }]),
        };
        assert!(back, "{name}: the undo: {undo:?}");
        let undo_bytes = undo[0].encode(Build::Development).unwrap().len();
        assert!(undo_bytes * 4 < suffix, "{name}: the undo's {undo_bytes} bytes, against {suffix} of the entries above it");
        let mut undone = after.clone();
        for q in diff(&after, &stacked).unwrap() {
            undone = q.apply(Some(&undone), &mut bk.clone()).unwrap();
        }
        assert!(painted(&undone) == p, "{name}: undone");
        // Applied to another version of the object: refused.
        assert!(matches!(patch.apply(Some(&after), &mut bk.clone()), Err(FormatError::BaseMismatch { .. })), "{name}: on another version");
    }
    // Refused: the top entry, past it, an entry of another id.
    let Patch::StackEntryEdit { before, outline, .. } = painted_patch(id, &p, &restyled, &mut DeltaWork::default()).unwrap() else { unreachable!() };
    let top = u32::try_from(p.entries.len() - 1).unwrap();
    let mut stranger = p.entries[1].clone();
    {
        let mut changed = stranger.to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.id = bk.ids.allocate().unwrap();
        }
        stranger = Entry::new(changed).unwrap();
    }
    let held = p.entries[3].clone();
    for (what, index, entry, insert) in [
        ("the top", top, None, false),
        ("past the top", top + 5, None, false),
        ("another id", 1, Some(stranger.clone()), false),
        ("an insert past the top", top + 1, Some(stranger.clone()), true),
        ("an insert of an id the stack holds", 1, Some(held), true),
        ("an insert of no entry", 1, None, true),
    ] {
        let bad = Patch::StackEntryEdit { id, before, index, entry, insert, outline: outline.clone() };
        let refused = bad.apply(Some(&stacked), &mut bk.clone());
        // Refused by this record's own checks, before `doc`'s.
        assert!(matches!(refused, Err(FormatError::Doc(fantasymapcraft_doc::DocError::OutOfRange { field: "index" | "entry" }))), "{what}: {refused:?}");
    }
    // An insert just below the top entry is below it.
    let below_top = Patch::StackEntryEdit { id, before, index: top, entry: Some(stranger), insert: true, outline: Default::default() };
    assert!(below_top.apply(Some(&stacked), &mut bk.clone()).is_ok(), "an insert below the top entry was refused");
    // Every other change keeps its patch: an append, the top entry's edit, two entries changed, and
    // one entry changed with the base.
    let mut appended = p.clone();
    appended.entries.push(p.entries[1].clone());
    {
        let mut changed = (*appended.entries.last_mut().unwrap()).to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.id = bk.ids.allocate().unwrap();
        }
        *appended.entries.last_mut().unwrap() = Entry::new(changed).unwrap();
    }
    assert!(matches!(painted_patch(id, &p, &appended, &mut DeltaWork::default()), Some(Patch::StackEdit { .. })));
    let mut top_edited = p.clone();
    {
        let mut changed = (*top_edited.entries.last_mut().unwrap()).to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.seed = Seed(7);
        }
        *top_edited.entries.last_mut().unwrap() = Entry::new(changed).unwrap();
    }
    assert!(matches!(painted_patch(id, &p, &top_edited, &mut DeltaWork::default()), Some(Patch::StackEdit { .. })));
    let mut two = restyled.clone();
    {
        let mut changed = two.entries[3].to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.seed = Seed(98);
        }
        two.entries[3] = Entry::new(changed).unwrap();
    }
    assert!(matches!(painted_patch(id, &p, &two, &mut DeltaWork::default()), Some(Patch::StackEdit { keep: 1, .. })));
    let mut taken_and_changed = removed.clone();
    {
        let mut changed = taken_and_changed.entries[4].to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.seed = Seed(97);
        }
        taken_and_changed.entries[4] = Entry::new(changed).unwrap();
    }
    assert!(matches!(painted_patch(id, &p, &taken_and_changed, &mut DeltaWork::default()), Some(Patch::StackEdit { keep: 2, .. })));
    let mut put_in_and_changed = inserted.clone();
    {
        let mut changed = put_in_and_changed.entries[5].to_content();
        if let EntryContent::Polygon(e) = &mut changed {
            e.seed = Seed(96);
        }
        put_in_and_changed.entries[5] = Entry::new(changed).unwrap();
    }
    assert!(matches!(painted_patch(id, &p, &put_in_and_changed, &mut DeltaWork::default()), Some(Patch::StackEdit { keep: 2, .. })));
    let run = bk.ids.allocate().unwrap();
    let mut based = restyled.clone();
    based.base = Some(fantasymapcraft_brush_model::Base {
        outline: p.outline.with_owners(&|_| fantasymapcraft_brush_model::Owner::BaseRun(run)),
        runs: vec![
            fantasymapcraft_brush_model::BaseRun::new(fantasymapcraft_brush_model::BaseRunContent {
                id: run,
                brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
                seed: Seed(3),
                overrides: Default::default(),
                channels: Vec::new(),
                settled: None,
            })
            .unwrap(),
        ],
    });
    assert!(matches!(painted_patch(id, &p, &based, &mut DeltaWork::default()), Some(Patch::PaintedEdit { .. })));
    // A tag the build does not know is refused by its name.
    let mut unknown = MAGIC.to_vec();
    unknown.extend_from_slice(&PATCH_VERSION.to_le_bytes());
    unknown.extend_from_slice(br#"{"stack_entry_edit_v2":{"id":1}}"#);
    let refused = Patch::decode(&unknown, Build::Development).unwrap_err();
    assert!(fantasymapcraft_base::Explain::message(&refused).english().contains("stack_entry_edit_v2"), "{refused:?}");
}

/// Settles (P1b-T4, D130) on a coast of 100 vertices with four fills above it, as
/// [`stack_entry_edits`] builds its own: its oldest
/// three entries (the coast's own, the derived fill and the fill owning the notch) settled into a
/// base whose runs own their coast, the stored outline's owners renamed; that settle undone (the
/// three put back, the base cleared); settled again, then the next fill settled over that base
/// (its run owning a notch of the base's coast: the base set as an edit of the old base's).
fn stack_settles() -> (Vec<Map>, Vec<Patch>, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushId, BrushRef, Owner, Painted, SettledRun};
    use fantasymapcraft_brush_model::{Entry, Mode, PolygonEntry};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let n = 100;
    let mut bk = Bookkeeping::default();
    let map = crate::world(&mut bk);
    let (map, coast) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, n), &mut bk).unwrap();
    let Payload::Painted { painted: p0, .. } = map.object(coast).unwrap().payload() else { unreachable!() };
    let square = MultiPolygon::new([Polygon::new(
        Ring::new([(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap(),
        [],
    )]);
    let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
    let fill =
        |id, seed: u64| Entry::polygon(PolygonEntry { id, brush: brush.clone(), seed: Seed(seed), mode: Mode::Add, body: square.clone(), tips: None }).unwrap();
    let first = bk.ids.allocate().unwrap();
    let derived = fantasymapcraft_base::ObjectId::derived(first, fantasymapcraft_base::CommandId::new(7).unwrap(), 1);
    let mut p1 = p0.clone();
    p1.entries.extend([fill(derived, 1), fill(bk.ids.allocate().unwrap(), 2), fill(bk.ids.allocate().unwrap(), 3), fill(bk.ids.allocate().unwrap(), 4)]);
    p1.outline = coast_version(n, Some((40, 2_000)), Some(&p0.outline), Owner::Entry(p1.entries[2].id()));
    let start = {
        let mut c = map.object(coast).unwrap().content().clone();
        let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = p1.clone();
        map.with_object(coast, c, &mut bk).unwrap()
    };
    let run = |id: fantasymapcraft_base::ObjectId| {
        BaseRun::new(BaseRunContent {
            id,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(3),
            overrides: Default::default(),
            channels: Vec::new(),
            settled: Some(SettledRun { draw_scale: None, segments: 1 << 16, tips: None }),
        })
        .unwrap()
    };
    let settled = |p: &Painted, n: usize| {
        let ids: Vec<_> = p.entries[..n].iter().map(|e| e.id()).collect();
        let rename = |o: Owner| match o {
            Owner::Entry(e) if ids.contains(&e) => Owner::BaseRun(e),
            o => o,
        };
        let outline = p.outline.with_owners(&rename);
        let runs = [p.entries[0].id(), p.entries[2].id()].into_iter().filter(|e| ids.contains(e)).map(run).collect();
        Painted { base: Some(Base { outline: outline.clone(), runs }), entries: p.entries[n..].to_vec(), outline }
    };
    let s1 = settled(&p1, 3);
    // The next fill settled over that base: its run owns a notch of the base's coast.
    let next = s1.entries[0].id();
    let mut s2 = Painted { entries: s1.entries[1..].to_vec(), ..s1.clone() };
    let base = s2.base.as_mut().unwrap();
    base.outline = coast_version(n, Some((70, 1_500)), Some(&base.outline), Owner::BaseRun(next));
    base.runs.push(run(next));
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(1 << 20);
    let set = |m: &Map, p: &Painted, bk: &mut Bookkeeping| {
        let mut c = m.object(coast).unwrap().content().clone();
        let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = p.clone();
        m.with_object(coast, c, bk).unwrap()
    };
    let steps = [(&p1, &s1), (&s1, &p1), (&p1, &s1), (&s1, &s2)];
    let mut out = vec![start];
    for (_, to) in steps {
        let next = set(out.last().unwrap(), to, &mut bk);
        out.push(next);
    }
    let patches = steps.iter().map(|(a, b)| painted_patch(coast, a, b, &mut DeltaWork::default()).unwrap()).collect();
    (out, patches, coast)
}

/// The settles as P1b-T4 wrote them (D130): the four patches of [`stack_settles`], each
/// `length u32 LE | bytes`. Made by this crate's own encoder at P1b-T4 (the test below checks the
/// encoder still gives them); our own work, no outside source.
const STACK_SETTLES: &[u8] = include_bytes!("fixtures/stack-settles-t4.bin");

/// The BLAKE3 of [`STACK_SETTLES`], recorded with it: the fixture itself is not edited.
const STACK_SETTLES_DIGEST: &str = "bbf3776242638f25b5c05bf3fef48681059ee65941193f12634bde23175d18ca";

/// The settle record is written to journals, so it keeps reading (D130; a change to its fields
/// takes a new tag or a version): the frozen settles (three entries settled into a new base, that
/// undone, settled again, one more settled over the base) decode from their bytes to the patches
/// the builder gives today (bound as they were written, by the legacy identity: since P1b-M1a a new
/// patch binds by content keys, [`as_written_before_keys`], and applying one checks the legacy
/// identity when the keyed one does not match), each replays to its map, and the encoder still
/// writes those bytes.
#[test]
fn the_stack_settles_keep_their_bytes_and_replay_from_frozen_bytes() {
    let hex: String = fantasymapcraft_base::blake3::Hasher::new().update(STACK_SETTLES).finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, STACK_SETTLES_DIGEST, "the fixture's bytes");
    let (maps, patches, _) = stack_settles();
    let patches = as_written_before_keys(&patches, &maps);
    let frozen = framed(STACK_SETTLES);
    let decoded: Vec<Patch> = frozen.iter().map(|b| Patch::decode(b, Build::Development).unwrap()).collect();
    assert_eq!(decoded, patches, "the frozen bytes read as the builder's patches");
    use fantasymapcraft_format::painted::BaseEdit;
    assert!(
        matches!(
            &decoded[..],
            [
                Patch::StackSettle { settled: 3, base: BaseEdit::Set { .. }, .. },
                Patch::StackSettle { settled: 0, base: BaseEdit::Clear, .. },
                Patch::StackSettle { settled: 3, .. },
                Patch::StackSettle { settled: 1, base: BaseEdit::Set { .. }, .. }
            ]
        ),
        "{decoded:?}"
    );
    assert!(matches!(&decoded[1], Patch::StackSettle { restore, .. } if restore.len() == 3));
    let mut session = Bookkeeping::default();
    let mut replayed = maps[0].clone();
    for (k, p) in decoded.iter().enumerate() {
        replayed = p.apply(Some(&replayed), &mut session).unwrap();
        assert_eq!(replayed.semantic_hash(), maps[k + 1].semantic_hash(), "frozen settle {k} replays to its map");
    }
    for (p, bytes) in patches.iter().zip(&frozen) {
        assert_eq!(&p.encode(Build::Development).unwrap(), bytes, "{p:?} is written as before");
    }
}

/// D130: a settle's record holds the base's change and the outline's chunks, never the entries
/// kept above (a stack of many-vertex fills above it); its undo the entries put back, not those
/// above; `diff` gives the builder's patch both ways; each round-trips and applies to the stack it
/// was made for, and is refused on another version (`BaseMismatch`). Refused by its own checks,
/// before `doc`'s: more settled than the stack holds, both settling and putting back, neither, a
/// kept base; and by `doc`'s, an entry put back whose id the stack already holds.
#[test]
fn a_stack_settle_takes_out_the_oldest_entries_and_writes_nothing_above_them() {
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Painted, PolygonEntry};
    use fantasymapcraft_doc::{ObjectContent, Payload};
    use fantasymapcraft_format::painted::BaseEdit;
    use fantasymapcraft_format::{diff, painted_patch};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let (maps, patches, id) = stack_settles();
    let painted = |m: &Map| match m.object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let set = |m: &Map, p: &Painted, bk: &mut Bookkeeping| {
        let mut c: ObjectContent = m.object(id).unwrap().content().clone();
        let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
        *painted = p.clone();
        m.with_object(id, c, bk).unwrap()
    };
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(1 << 21);
    // Twenty fills of many vertices above the stack: what a settle keeps.
    let (mut before, mut after) = (painted(&maps[0]), painted(&maps[1]));
    for k in 0..20i64 {
        let ring = Ring::new(
            (0..64i64).map(|i| GridPoint::new(1_000 * k + i * 7, 200_000 + (i % 2) * 50)).chain([GridPoint::new(1_000 * k + 500, 210_000)]),
            &fantasymapcraft_base::Limits::default(),
        )
        .unwrap();
        let fill = Entry::polygon(PolygonEntry {
            id: bk.ids.allocate().unwrap(),
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(k as u64),
            mode: Mode::Add,
            body: MultiPolygon::new([Polygon::new(ring, [])]),
            tips: None,
        })
        .unwrap();
        before.entries.push(fill.clone());
        after.entries.push(fill);
    }
    let kept: usize = after.entries.iter().map(|e| serde_json::to_vec(e).unwrap().len()).sum();
    let (unsettled, settled) = (set(&maps[0], &before, &mut bk), set(&maps[0], &after, &mut bk));
    let ours = |patches: Vec<Patch>| patches.into_iter().filter(|q| !matches!(q, Patch::Locked { .. })).collect::<Vec<_>>();
    for (name, from, to, a, b) in [("settle", &unsettled, &settled, &before, &after), ("undo", &settled, &unsettled, &after, &before)] {
        let patch = painted_patch(id, a, b, &mut DeltaWork::default()).unwrap();
        let Patch::StackSettle { settled: n, restore, before: fp, outline, base, .. } = &patch else { panic!("{name}: {patch:?}") };
        assert_eq!((*n, restore.len()), if name == "settle" { (3, 0) } else { (0, 3) }, "{name}");
        let bytes = patch.encode(Build::Development).unwrap();
        // The chunk patch with the same outline and base, which writes every entry left (what a
        // settle wrote before D130): this record is that without the entries kept above.
        let whole_stack = Patch::PaintedEdit { id, before: *fp, keep: 0, append: b.entries.clone(), outline: outline.clone(), base: base.clone() };
        let old = whole_stack.encode(Build::Development).unwrap().len();
        assert!(bytes.len() + kept * 9 / 10 < old, "{name}: {} bytes, against {old} writing the {kept} bytes of entries kept above", bytes.len());
        assert_eq!(Patch::decode(&bytes, Build::Development).unwrap(), patch, "{name}: round trip");
        assert!(painted(&patch.apply(Some(from), &mut bk.clone()).unwrap()) == *b, "{name}: applied, not the stack it was made for");
        assert_eq!(ours(diff(from, to).unwrap()), vec![patch.clone()], "{name}: diff's patch");
        assert!(matches!(patch.apply(Some(to), &mut bk.clone()), Err(FormatError::BaseMismatch { .. })), "{name}: on another version");
    }
    // Refused by its own checks.
    let Patch::StackSettle { before: fp, base, outline, .. } = &patches[0] else { unreachable!() };
    let back = painted(&maps[0]).entries[..3].to_vec();
    for (what, settled, restore, base) in [
        ("more than the stack", 9u32, Vec::new(), base.clone()),
        ("settling and putting back", 3, back.clone(), base.clone()),
        ("neither", 0, Vec::new(), base.clone()),
        ("a kept base", 3, Vec::new(), BaseEdit::Keep),
    ] {
        let bad = Patch::StackSettle { id, before: *fp, settled, restore, base, outline: outline.clone() };
        let refused = bad.apply(Some(&maps[0]), &mut bk.clone());
        assert!(matches!(refused, Err(FormatError::Doc(fantasymapcraft_doc::DocError::OutOfRange { field: "settled" | "base" }))), "{what}: {refused:?}");
    }
    // An entry put back whose id the stack holds: `doc` refuses the stack.
    let Patch::StackSettle { before: fp, outline, base, .. } = &patches[1] else { unreachable!() };
    let mut twice = back;
    twice[2] = painted(&maps[1]).entries[0].clone();
    let bad = Patch::StackSettle { id, before: *fp, settled: 0, restore: twice, base: base.clone(), outline: outline.clone() };
    assert!(bad.apply(Some(&maps[1]), &mut bk.clone()).is_err(), "an entry put back twice was applied");
}

/// R5 V3b's title patch is additive (C10): every patch before it keeps its bytes and replays from
/// its frozen fixture (the tests above, unchanged), and its own encoding is frozen here as this
/// build writes it into journals, spaces kept: written by this crate's encoder, our own work. An
/// exact value, as a byte compatibility contract is (a departure from rule 28).
#[test]
fn the_title_patch_keeps_its_bytes_and_replays_from_frozen_bytes() {
    const FROZEN: &[u8] = b"FMP0\0\0\0\0{\"map_title\":{\"title\":\"  Old  map \"}}";
    let patch = Patch::MapTitle { title: "  Old  map ".into() };
    assert_eq!(patch.encode(Build::Development).unwrap(), FROZEN);
    assert_eq!(Patch::decode(FROZEN, Build::Development).unwrap(), patch);
    let mut bk = Bookkeeping::default();
    let map = Map::new(meta(MapKind::World), &mut bk).unwrap();
    let titled = Patch::decode(FROZEN, Build::Development).unwrap().apply(Some(&map), &mut bk).unwrap();
    assert_eq!(titled.meta().title, "  Old  map ");
}

/// Pin the pre-visibility field boundary: an older strict schema must never silently show a
/// hidden fill. Values are opaque here; validation of each field belongs to doc's reader tests.
#[test]
fn a_reader_without_fill_visibility_refuses_hidden_fills() {
    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(deny_unknown_fields)]
    struct BeforeVisibility {
        shape: serde_json::Value,
        mix: serde_json::Value,
        spacing_mu: serde_json::Value,
        density: serde_json::Value,
        size: serde_json::Value,
        rotation: serde_json::Value,
        flip: serde_json::Value,
        edge_falloff: serde_json::Value,
        keep_on_land: serde_json::Value,
        seed: serde_json::Value,
        recipe_version: serde_json::Value,
        #[serde(default)]
        sources: serde_json::Value,
        #[serde(default)]
        adapts: serde_json::Value,
        #[serde(default)]
        settled: serde_json::Value,
    }
    let fantasymapcraft_doc::Payload::FillArea(mut fill) = fill_area(0, 4096).payload else { panic!("a fill fixture") };
    let visible = serde_json::to_value(&fill).unwrap();
    assert!(visible.get("hidden").is_none());
    serde_json::from_value::<BeforeVisibility>(visible).unwrap();
    fill.hidden = true;
    let hidden = serde_json::to_value(&fill).unwrap();
    assert!(serde_json::from_value::<fantasymapcraft_doc::FillArea>(hidden.clone()).unwrap().hidden);
    let refusal = serde_json::from_value::<BeforeVisibility>(hidden).err().unwrap().to_string();
    assert!(refusal.contains("unknown field `hidden`"), "{refusal}");
}

/// A patch applied as one made here (`Map::with_object_edited`, which checks of a painted stack what
/// the patch changes) gives what applying it as a replay does (`apply`, which checks it whole): the same map,
/// or the same refusal, for every chunk patch, stack entry edit, insert and settle of the frozen
/// corpora on every map of its corpus, and for a stroke whose entry was lost from its patch; and
/// what the live check of a stroke's patch reads lies near its notch, on a coast four times as long too.
#[test]
fn a_patch_made_here_gives_what_its_replay_does_reading_what_it_changes() {
    use fantasymapcraft_base::{ObjectId, Seed};
    use fantasymapcraft_brush_model::outline::{CHUNK_WINDOW, DeltaWork};
    use fantasymapcraft_brush_model::{BrushId, BrushModelError, BrushRef, CheckWork, Entry, Mode, Owner, PolygonEntry};
    use fantasymapcraft_doc::{DocError, Payload};
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let both = |p: &Patch, map: &Map, bk: &Bookkeeping, work: &mut CheckWork| {
        let replayed = p.apply(Some(map), &mut bk.clone());
        let live = p.apply_with(Some(map), &mut bk.clone(), &mut |map, id, content, bk| map.with_object_edited(id, content, bk, work));
        let outcome = |r: &Result<Map, FormatError>| r.as_ref().map(Map::semantic_hash).map_err(Clone::clone);
        assert_eq!(outcome(&live), outcome(&replayed), "live (left) and replayed: {p:?}");
        replayed
    };
    let (mut applied, mut refused, mut whole) = (0, 0, 0);
    let entry_edits = stack_entry_edits();
    let settles = stack_settles();
    for (maps, patches) in [chunk_patches(), (entry_edits.0, entry_edits.1), stack_entry_inserts(), (settles.0, settles.1)] {
        for p in &patches {
            for map in &maps {
                let mut work = CheckWork::default();
                match both(p, map, &Bookkeeping::default(), &mut work) {
                    Ok(_) => applied += 1,
                    Err(_) => refused += 1,
                }
                whole += work.whole;
            }
        }
    }
    assert!(applied > 10 && refused > 10 && whole < applied, "{applied} applied, {whole} of them checked whole, {refused} refused");

    let square = MultiPolygon::new([Polygon::new(
        Ring::new([(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| GridPoint::new(x, y)), &fantasymapcraft_base::Limits::default()).unwrap(),
        [],
    )]);
    let fill = |id: ObjectId| {
        let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
        Entry::polygon(PolygonEntry { id, brush, seed: Seed(1), mode: Mode::Add, body: square.clone(), tips: None }).unwrap()
    };
    // A notch changes the chunks within a window of it on each side; those reach a chunk further.
    let near = 5 * CHUNK_WINDOW as u64;
    for n in [15_000, 60_000] {
        let mut bk = Bookkeeping::default();
        let map = crate::world(&mut bk);
        let (map, coast) = map.with_new_object(CoreKind::WorldLand, None, crate::coast(&mut bk, n), &mut bk).unwrap();
        let Payload::Painted { painted: p0, .. } = map.object(coast).unwrap().payload() else { unreachable!() };
        let stroke = fill(bk.ids.allocate().unwrap());
        let mut p1 = p0.clone();
        p1.entries.push(stroke.clone());
        p1.outline = coast_version(n, Some((n / 2, 2_000)), Some(&p0.outline), Owner::Entry(stroke.id()));
        let patch = painted_patch(coast, p0, &p1, &mut DeltaWork::default()).unwrap();
        let mut work = CheckWork::default();
        both(&patch, &map, &bk, &mut work).unwrap();
        assert!(work.whole == 0 && work.vertices > 0, "{n}: {work:?}");
        assert!(work.vertices < near && work.spans < near && work.nodes < near, "{n}: not near the notch alone: {work:?}");
        // The same patch without its entry: its spans name an owner the stack does not have.
        let Patch::PaintedEdit { id, before, keep, outline, base, .. } = patch else { panic!("not a chunk patch") };
        let lost = Patch::PaintedEdit { id, before, keep, append: Vec::new(), outline, base };
        let refusal = both(&lost, &map, &bk, &mut CheckWork::default()).unwrap_err();
        assert_eq!(refusal, FormatError::from(DocError::from(BrushModelError::UnknownOwner { id: stroke.id() })), "{n}");
    }
}

/// R5 CO2b: land moved whole, with the strokes over its settled base, is written as the step alone
/// both ways, however many strokes and vertices it has; applied, it gives the moved land. It is
/// refused on another version of the land, and when anything would leave the map. A move with
/// another edit in it is written as what changed.
#[test]
fn a_whole_move_is_written_as_the_step_alone() {
    use fantasymapcraft_brush_model::Painted;
    use fantasymapcraft_brush_model::outline::DeltaWork;
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_format::painted_patch;
    use fantasymapcraft_geom::GridPoint;
    let (maps, _, id) = stack_settles();
    let map = &maps[1];
    let limits = map.meta().limits;
    let painted = |m: &Map| match m.object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => unreachable!(),
    };
    let here = painted(map);
    assert!(here.base.is_some() && !here.entries.is_empty());
    let there = here.moved(GridPoint::new(5001, -77), &limits).unwrap();
    let between = |a: &Painted, b: &Painted| painted_patch(id, a, b, &mut DeltaWork::default()).unwrap();
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(1 << 21);
    let (out, back) = (between(&here, &there), between(&there, &here));
    assert!(matches!((&out, &back), (Patch::PaintedMove { by: [5001, -77], .. }, Patch::PaintedMove { by: [-5001, 77], .. })), "{out:?} {back:?}");
    let moved = Patch::decode(&out.encode(Build::Development).unwrap(), Build::Development).unwrap().apply(Some(map), &mut bk).unwrap();
    assert!(painted(&moved) == there);
    assert_eq!(back.apply(Some(&moved), &mut bk).unwrap().semantic_hash(), map.semantic_hash());

    assert!(matches!(out.apply(Some(&moved), &mut bk), Err(FormatError::BaseMismatch { .. })), "another version");
    let Patch::PaintedMove { before, .. } = out else { unreachable!() };
    let off = Patch::PaintedMove { id, before, by: [limits.max_extent_quanta(), 0] };
    assert!(off.apply(Some(map), &mut bk).is_err());

    let erased = |p: &Painted| Painted { outline: Default::default(), ..p.clone() };
    assert!(matches!(between(&erased(&here), &erased(&there)), Patch::PaintedMove { by: [5001, -77], .. }), "land erased whole");

    let mut shorter = there.clone();
    shorter.entries.pop();
    assert!(!matches!(between(&here, &shorter), Patch::PaintedMove { .. }));
}

/// Patches applied together give the map, the ids and the generations each gives after the other, and are refused where one of them is:
/// symbols in runs, in one layer and another, with other edits and other objects between them.
#[test]
fn patches_applied_together_are_as_each_after_the_other() {
    let mut word = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |below: u64| {
        word ^= word << 13;
        word ^= word >> 7;
        word ^= word << 17;
        word % below
    };
    for round in 0..60 {
        let mut bk = Bookkeeping::default();
        let map = crate::world(&mut bk);
        let start = bk.clone();
        // Recorded one after the other, as an edit makes them.
        let (mut one, mut patches) = (map.clone(), Vec::new());
        for _ in 0..next(40) {
            let id = fantasymapcraft_base::ObjectId::from_raw(bk.ids.floor() + if next(12) == 0 { next(5) } else { 0 }).unwrap();
            let layer = (next(3) > 0).then(|| one.layer(CoreKind::WorldTerrain).unwrap().insert_into);
            let insert = |content| Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer, id, content };
            let first = one.layer(CoreKind::WorldTerrain).unwrap().nodes.iter().flat_map(|n| n.objects()).next().copied();
            let patch = match (next(12), first) {
                (0, _) => insert(fill_area(next(4000) as i64, 200)),
                (1, Some(gone)) => Patch::ObjectRemove { id: gone },
                (2, _) => Patch::MapTitle { title: format!("{}", next(9)) },
                _ => insert(instance(next(9000) as i64, None)),
            };
            one = patch.apply(Some(&one), &mut bk).unwrap();
            patches.push(patch);
        }
        let mut together = start.clone();
        let all = Patch::apply_all(&patches, &map, &mut together, &mut Map::with_object).unwrap();
        assert_eq!(all.semantic_hash(), one.semantic_hash(), "round {round}");
        assert!(all.layers() == one.layers(), "round {round}: in the same order");
        // Generations are a session's own, so by the order they were given in.
        let given = |m: &Map| {
            let mut all: Vec<_> = m.objects().iter().map(|o| (o.generation(), o.id())).collect();
            all.sort_unstable();
            all.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
        };
        assert_eq!(given(&all), given(&one));
        assert_eq!(together.ids.floor(), bk.ids.floor());

        // One whose id is taken by then is refused by both.
        if let Some(Patch::ObjectInsert { core, layer, id, .. }) = patches.first() {
            patches.push(Patch::ObjectInsert { core: *core, layer: *layer, id: *id, content: instance(1, None) });
            let mut bk = start.clone();
            let each = patches.iter().try_fold(map.clone(), |m, p| p.apply(Some(&m), &mut bk)).unwrap_err();
            let all = Patch::apply_all(&patches, &map, &mut start.clone(), &mut Map::with_object).unwrap_err();
            assert_eq!(all.to_string(), each.to_string());
        }
    }
}

/// The same, of lists nobody checked: symbols that name fills below them, among them and past them all, ids taken, skipped and derived, a
/// layer that is not there, a symbol that is none, an object that goes. What each after the other gives is what all together give: the map,
/// or the refusal, and either way the ids the session has passed.
#[test]
fn unchecked_patches_applied_together_end_as_each_after_the_other() {
    use fantasymapcraft_doc::Payload;
    let mut word = 0x2545_f491_4f6c_dd1du64;
    let mut next = |below: u64| {
        word ^= word << 13;
        word ^= word >> 7;
        word ^= word << 17;
        word % below
    };
    let id = |raw: u64| fantasymapcraft_base::ObjectId::from_raw(raw).unwrap();
    let mut start = Bookkeeping::default();
    let map = crate::world(&mut start);
    let home = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let mut ends = [0; 4];
    for round in 0..4000 {
        // Rarely wrong, so that lists come through too, in part or whole.
        let odd = [400, 40][round % 2];
        let (begin, len) = (start.ids.floor(), 1 + next(12));
        let mut at = begin;
        let mut patches = Vec::new();
        for _ in 0..len {
            let names = match next(odd / 4) {
                0 => Some(at + 1 + next(2 * len)),
                1 => Some(at),
                2 => Some(at + 100),
                3 => Some(u64::MAX >> 1),
                4..=8 => Some(1 + next(at - 1)),
                _ => None,
            };
            let mut content = instance(next(9000) as i64, names.map(|n| (id(n), 0)));
            if next(odd) == 0 {
                let Payload::Instance { xform, .. } = &mut content.payload else { unreachable!() };
                xform.scale = 0;
            }
            let layer = [None, Some(home), Some(LayerId(id(9999)))][if next(odd) == 0 { 2 } else { next(8).min(1) as usize }];
            let own = match next(odd) {
                0 => at.saturating_sub(1 + next(3)).max(1),
                1 => at + 1 + next(3),
                2 => (1 << 63) + at,
                _ => at,
            };
            patches.push(Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer, id: id(own), content });
            at = at.max(own.min(1 << 62) + 1);
            if next(odd) == 0 {
                patches.push(Patch::ObjectRemove { id: id(begin + next(len)) });
            }
        }
        let (mut one, mut all) = (start.clone(), start.clone());
        let each = patches.iter().try_fold(map.clone(), |m, p| p.apply(Some(&m), &mut one));
        let together = Patch::apply_all(&patches, &map, &mut all, &mut Map::with_object);
        assert_eq!(all.ids.floor(), one.ids.floor(), "round {round}: {patches:?}");
        match (each, together) {
            (Ok(each), Ok(together)) => {
                assert_eq!(together.semantic_hash(), each.semantic_hash(), "round {round}");
                assert!(together.layers() == each.layers(), "round {round}: {patches:?}");
                ends[usize::from(len > 1)] += 1;
            }
            (Err(each), Err(together)) => {
                assert_eq!(together.to_string(), each.to_string(), "round {round}: {patches:?}");
                ends[2 + usize::from(patches.len() > 1)] += 1;
            }
            (each, together) => panic!("round {round}: {:?} after one another, {:?} together: {patches:?}", each.map(|_| ()), together.map(|_| ())),
        }
    }
    assert!(ends[1] > 500 && ends[3] > 500, "lists that come through and lists that do not: {ends:?}");
}
