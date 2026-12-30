//! The bundle: round trip, determinism, versions, the build policy and agreement of its parts.

use fantasymapcraft_doc::{Bookkeeping, CellGrid, Map, MapKind};
use fantasymapcraft_format::bundle::{self, FORMER_MIMETYPE, MIMETYPE};
use fantasymapcraft_format::zip::{self, Entry};
use fantasymapcraft_format::{Build, BundleLimits, FileFormat, FormatError};
use fantasymapcraft_geom::CellSize;
use fantasymapcraft_journal::Seq;
use serde_json::Value;

use crate::{bundle_bytes, meta, stamp, world};

fn read(bytes: &[u8]) -> Result<bundle::Opened, FormatError> {
    bundle::read(bytes, &BundleLimits::default(), Build::Development, &mut Bookkeeping::default())
}

/// The bundle's `meta.json` as JSON, and its document bytes.
fn parts(bytes: &[u8]) -> (Value, Vec<u8>) {
    let entries = zip::read(bytes, &BundleLimits::default()).unwrap();
    (serde_json::from_slice(&entries[1].data).unwrap(), entries[2].data.to_vec())
}

/// A bundle with `meta.json` and `document.json` as given.
fn rebuild(meta: &Value, document: &[u8]) -> Vec<u8> {
    typed(MIMETYPE, meta, document)
}

/// [`rebuild`], of the type given.
fn typed(mimetype: &str, meta: &Value, document: &[u8]) -> Vec<u8> {
    let meta = serde_json::to_vec(meta).unwrap();
    let entries = [Entry::stored("mimetype", mimetype.as_bytes()), Entry::stored("meta.json", &meta), Entry::stored("document.json", document)];
    zip::write(&entries, &BundleLimits::default()).unwrap()
}

/// The features a file lists, but for the one that every file of the draft does: a draft's own, which a final version's never lists.
fn listed(bytes: &[u8]) -> Vec<String> {
    let uses = parts(bytes).0.get("uses").and_then(|u| u.as_array().cloned()).unwrap_or_default();
    let ids: Vec<String> = uses.iter().map(|u| u["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(ids.contains(&"short-settings".to_owned()), bundle::DRAFT, "every map written while the version is a draft, and none after");
    ids.into_iter().filter(|id| id != "short-settings").collect()
}

/// [`listed`] of a map that uses the feature `id` of the draft.
fn while_a_draft(id: &str) -> Vec<String> {
    if bundle::DRAFT { vec![id.to_owned()] } else { Vec::new() }
}

#[test]
fn maps_of_every_kind_round_trip_with_their_floors_and_stamp() {
    let mut bk = Bookkeeping::default();
    let city = Map::new(meta(MapKind::City), &mut bk).unwrap();
    let battle = Map::new(fantasymapcraft_doc::MapMeta { grid: Some(CellGrid::new(CellSize::new(10).unwrap())), ..meta(MapKind::Battle) }, &mut bk).unwrap();
    for (case, map) in [("world", world(&mut bk)), ("city", city), ("battle", battle)] {
        let bytes = bundle_bytes(&map, &bk, 412);
        let mut session = Bookkeeping::default();
        let opened = bundle::read(&bytes, &BundleLimits::default(), Build::Development, &mut session).unwrap();
        assert_eq!(opened.map.semantic_hash(), map.semantic_hash(), "{case}: the content survives");
        assert_eq!(opened.floors.seq_high_water, Seq::new(412), "{case}");
        assert_eq!(opened.floors.id_floor, bk.ids.floor(), "{case}");
        assert_eq!(opened.stamp, stamp(), "{case}");
        assert!(session.ids.floor() >= bk.ids.floor(), "{case}: the session never hands out an id the map had");
    }
}

#[test]
fn the_same_map_gives_the_same_bytes_and_reading_then_writing_changes_nothing() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let bytes = bundle_bytes(&map, &bk, 7);
    assert_eq!(bundle_bytes(&map, &bk, 7), bytes);
    // #359 / D96: raising admission limits must leave smaller saves byte-for-byte unchanged.
    let former = BundleLimits::new(64 << 20, 3, 32 << 20, 64 << 20).unwrap();
    let old_bytes = bundle::write(&map, &bk, Seq::new(7), &stamp(), &former, Build::Development).unwrap();
    assert_eq!(bytes, old_bytes);
    let old_read = bundle::read(&bytes, &former, Build::Development, &mut Bookkeeping::default()).unwrap();
    assert_eq!(old_read.map.semantic_hash(), map.semantic_hash());
    let mut session = Bookkeeping::default();
    let opened = bundle::read(&bytes, &BundleLimits::default(), Build::Development, &mut session).unwrap();
    assert_eq!(bundle_bytes(&opened.map, &session, 7), bytes, "a read map writes back byte for byte");
    // Standard ZIP layout: the mimetype is stored first, readable at a fixed offset.
    assert_eq!(&bytes[30..38], b"mimetype");
    assert_eq!(&bytes[38..38 + MIMETYPE.len()], MIMETYPE.as_bytes());
}

#[test]
fn newer_unknown_and_unmarked_files_are_refused_and_release_builds_refuse_a_draft() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let bytes = bundle_bytes(&map, &bk, 1);
    let (meta, document) = parts(&bytes);

    // A later version's file is refused for that, even with fields this build does not know.
    let mut newer = meta.clone();
    let next = bundle::VERSION + 1;
    newer["version"] = next.into();
    newer["layers_v3"] = true.into();
    let needs = FormatError::Newer { version: next, app_version: meta["app_version"].as_str().unwrap().into(), needs: Default::default() };
    let file = rebuild(&newer, &document);
    assert_eq!(read(&file).unwrap_err(), needs);
    // So is one whose archive this build cannot read or admit past its first two entries.
    let end = file.len() - 40;
    let mut other_archive = file[..end].to_vec();
    other_archive.extend_from_slice(b"another kind of directory");
    assert_eq!(read(&other_archive).unwrap_err(), needs);
    assert_eq!(bundle::needs_newer(&file[..1024]), Some(needs.clone()), "its start is enough");
    let small = BundleLimits::new(file.len() as u64 - 1, 16, 1 << 10, 1 << 10).unwrap();
    assert_eq!(bundle::read(&file, &small, Build::Development, &mut Bookkeeping::default()).unwrap_err(), needs);
    assert_eq!(bundle::needs_newer(&bytes), None);

    // While the version is a draft its files say so; the final version's do not.
    assert_eq!(meta.get("unstable").is_some(), bundle::DRAFT);
    let mut stable = meta.clone();
    stable["unstable"] = false.into();
    assert_eq!(read(&rebuild(&stable, &document)).is_err(), bundle::DRAFT);
    let mut draft = meta.clone();
    draft["unstable"] = true.into();
    let draft = rebuild(&draft, &document);
    assert_eq!(bundle::read(&draft, &BundleLimits::default(), Build::Release, &mut Bookkeeping::default()).unwrap_err(), FormatError::Unstable);

    let mut other = meta.clone();
    other["format"] = "somebody.else".into();
    assert!(matches!(read(&rebuild(&other, &document)), Err(FormatError::NotAMap { .. })));

    let mut extra = meta.clone();
    extra["surprise"] = 1.into();
    assert!(matches!(read(&rebuild(&extra, &document)), Err(FormatError::Parse { .. })), "unknown fields are refused");

    // Release builds neither read nor write a draft, whatever they ask for; the final version they do.
    let refused = bundle::DRAFT.then_some(FormatError::Unstable);
    let release = bundle::read(&bytes, &BundleLimits::default(), Build::Release, &mut Bookkeeping::default());
    assert_eq!(release.err(), refused);
    let written = bundle::write(&map, &bk, Seq::new(1), &stamp(), &BundleLimits::default(), Build::Release);
    assert_eq!(written.err(), refused);
    assert!(read(&rebuild(&meta, &document)).is_ok(), "the unchanged parts read");
}

/// A map that uses a feature this version does not know is refused for that, in words that say what it is and which program
/// opens it, from its start alone and whatever else is wrong with it or unknown in it. One that lists a feature wrongly is
/// refused as any damaged file.
#[test]
fn a_map_that_uses_a_later_feature_is_refused_with_what_it_uses_and_what_to_do() {
    let mut bk = Bookkeeping::default();
    let bytes = bundle_bytes(&crate::every_kind(&mut bk), &bk, 1);
    let (meta, document) = parts(&bytes);
    assert_eq!(listed(&bytes), Vec::<String>::new(), "a map that uses nothing newer lists nothing");
    let newer = fantasymapcraft_testkit::newer::file(&bytes).unwrap();
    let refused = |bytes: &[u8]| read(bytes).unwrap_err().to_string();
    assert_eq!(refused(&newer), fantasymapcraft_testkit::newer::SAYS);
    assert_eq!(refused(&newer[..newer.len() / 2]), fantasymapcraft_testkit::newer::SAYS, "cut short");
    assert_eq!(bundle::needs_newer(&newer[..2048]).unwrap().to_string(), fantasymapcraft_testkit::newer::SAYS);
    assert!(refused(&fantasymapcraft_testkit::newer::next_version(&bytes).unwrap()).contains("Update the program to open it"));

    let with = |uses: serde_json::Value| {
        let mut meta = meta.clone();
        meta["uses"] = uses;
        read(&rebuild(&meta, &document)).map(|_| ()).unwrap_err()
    };
    assert!(matches!(with(serde_json::json!("rain")), FormatError::Parse { .. }));
    // What a later program says of a feature beside its name does not hide it.
    let more = with(serde_json::json!([{ "id": "rain", "name": "Rain", "since": "1.2", "why": [1, 2] }]));
    assert!(more.to_string().starts_with("This map was made with a newer FantasyMapCraft (1.2 or later; it uses rain)."), "{more}");
    let two = with(serde_json::json!([{ "id": "rain", "name": "Rain", "since": "1.2" }, { "id": "snow", "name": "Snow", "since": "2.0" }]));
    assert!(two.to_string().starts_with("This map was made with a newer FantasyMapCraft (2.0 or later; it uses rain, snow)."), "{two}");
    // What is nothing to see has no words: the version alone is told.
    let unseen = with(serde_json::json!([{ "id": "tidier", "since": "1.4" }]));
    assert!(unseen.to_string().starts_with("This map was made with a newer FantasyMapCraft (1.4 or later). Update the program"), "{unseen}");
    assert_eq!(unseen.newer("Isles").unwrap().english(), "“Isles” was made with a newer FantasyMapCraft (1.4 or later).");
}

/// Rock that water runs through is not known to earlier programs, which would draw it over the water: such a map says so, and by that they refuse
/// it. The same map with the rock as it was before says nothing and is theirs.
#[test]
fn rock_that_water_runs_through_is_listed_for_the_programs_without_it() {
    use fantasymapcraft_doc::{CoreKind, ObjectContent, Payload, Surface, SurfaceKind};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let ring = Ring::new([(0, 0), (4096, 0), (0, 4096)].map(|(x, y)| GridPoint::new(x, y)), &Default::default()).unwrap();
    let ground = MultiPolygon::new([Polygon::new(ring, [])]);
    let written = |water_through: bool| {
        let mut bk = Bookkeeping::default();
        let map = fantasymapcraft_doc::Map::new(crate::meta(fantasymapcraft_doc::MapKind::Battle), &mut bk).unwrap();
        let rock = Surface { water_through, ..Surface::new(SurfaceKind::Rock, ground.clone()) };
        let map = map.with_new_object(CoreKind::BattleGround, None, ObjectContent::new("Cliff", Payload::Surface(rock)), &mut bk).unwrap().0;
        let needs = fantasymapcraft_format::needed(&map).is_some_and(|(names, _)| names.contains("water through cliffs"));
        assert_eq!(needs, water_through && bundle::DRAFT);
        let bytes = bundle_bytes(&map, &bk, 1);
        assert_eq!(read(&bytes).unwrap().map.semantic_hash(), map.semantic_hash());
        bytes
    };
    let (new, old) = (written(true), written(false));
    assert_eq!((listed(&new), listed(&old)), (while_a_draft("water-through-rock"), Vec::new()));
    if !bundle::DRAFT {
        return;
    }
    let format = |bytes: &[u8]| bundle::format_of(bytes).unwrap();
    assert!(format(&new).raises(&format(&old)) && !format(&old).raises(&format(&new)));

    // A list that says other than the map is damage: the map would open where it cannot be kept, or be refused where it can.
    let uses = |bytes: &[u8], uses: Option<serde_json::Value>| {
        let (mut meta, document) = parts(bytes);
        meta.as_object_mut().unwrap().remove("uses");
        meta.as_object_mut().unwrap().extend(uses.map(|uses| ("uses".to_owned(), uses)));
        rebuild(&meta, &document)
    };
    let listed = parts(&new).0["uses"].clone();
    // A map of before what every map lists now lists nothing.
    assert!(read(&uses(&new, Some(listed.clone()))).is_ok() && read(&uses(&old, None)).is_ok());
    for file in [uses(&new, None), uses(&old, Some(listed.clone()))] {
        let mut bk = Bookkeeping::default();
        let refused = bundle::read(&file, &BundleLimits::default(), Build::Development, &mut bk).unwrap_err();
        assert_eq!(refused, FormatError::Inconsistent { field: "uses" });
        assert_eq!(bk.ids.floor(), Bookkeeping::default().ids.floor(), "and nothing was taken in");
    }
    // One that a later program lists beside it is still that program's.
    let mut later = listed;
    later.as_array_mut().unwrap().insert(0, serde_json::json!({ "id": "upright-maps", "name": "Upright maps", "since": "1.3" }));
    assert!(matches!(read(&uses(&old, Some(later))), Err(FormatError::Newer { .. })));
}

/// A Battle map whose rocks have height on top says so, with a rock on it or none: programs before do not know the mark and refuse it by the
/// list, in words that say what it is. A map of before has neither, whatever is painted on it.
#[test]
fn a_map_with_raised_rocks_is_listed_for_the_programs_without_them() {
    use fantasymapcraft_doc::{CoreKind, MapKind, MapSettings, ObjectContent, Payload, Surface, SurfaceKind};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let ring = Ring::new([(0, 0), (200_000, 0), (0, 200_000)].map(|(x, y)| GridPoint::new(x, y)), &Default::default()).unwrap();
    let written = |raised_rocks: bool, rock: bool| {
        let mut bk = Bookkeeping::default();
        let map = fantasymapcraft_doc::Map::new(crate::meta(MapKind::Battle), &mut bk).unwrap();
        let mut map = map.with_settings(MapSettings { raised_rocks, ..map.settings().clone() }).unwrap();
        if rock {
            let rock = Surface::new(SurfaceKind::Rock, MultiPolygon::new([Polygon::new(ring.clone(), [])]));
            map = map.with_new_object(CoreKind::BattleGround, None, ObjectContent::new("Cliff", Payload::Surface(rock)), &mut bk).unwrap().0;
        }
        let bytes = bundle_bytes(&map, &bk, 1);
        let back = read(&bytes).unwrap().map;
        assert!(back.semantic_hash() == map.semantic_hash() && back.settings().raised_rocks == raised_rocks);
        bytes
    };
    let format = |bytes: &[u8]| bundle::format_of(bytes).unwrap();
    for rock in [false, true] {
        let (new, old) = (written(true, rock), written(false, rock));
        assert_eq!((listed(&new), listed(&old)), (while_a_draft("raised-rocks"), Vec::new()), "rock: {rock}");
        if !bundle::DRAFT {
            continue;
        }
        assert!(format(&new).raises(&format(&old)) && !format(&old).raises(&format(&new)));
        // A list that says other than the map is damage.
        let (mut meta, document) = parts(&new);
        let listed = meta.as_object_mut().unwrap().remove("uses").unwrap();
        assert!(matches!(read(&rebuild(&meta, &document)), Err(FormatError::Inconsistent { field: "uses" })));
        let (mut meta, document) = parts(&old);
        meta["uses"] = listed;
        assert!(matches!(read(&rebuild(&meta, &document)), Err(FormatError::Inconsistent { field: "uses" })));
    }
}

/// What a pack made by others calls itself comes with the map, and is listed for the programs that do not know it; the summary, which every
/// program reads and which has little room, leaves it out. It is no content: a map with it is the map without. A name that is none, and one
/// where none may stand, is damage.
#[test]
fn the_name_of_a_pack_made_by_others_comes_with_the_map() {
    use fantasymapcraft_doc::{CoreKind, MapKind, ObjectContent, PackRef, Payload, PlacementOverrides, RefId, SymbolChoice};
    let named = |id: &str, name: Option<&str>| PackRef { id: RefId::new(id).unwrap(), version: 1, content_hash: [6; 32], name: name.map(str::to_owned) };
    let map = |bk: &mut Bookkeeping, pack: PackRef| {
        let map = fantasymapcraft_doc::Map::new(crate::meta(MapKind::World), bk).unwrap();
        map.with_look(map.look().clone(), vec![pack])
    };
    let mut bk = Bookkeeping::default();
    let with = map(&mut bk, named("anna.desert", Some("砂漠"))).unwrap();
    let without = map(&mut Bookkeeping::default(), named("anna.desert", None)).unwrap();
    assert_eq!(with.semantic_hash(), without.semantic_hash());
    assert_eq!(with.packs(), without.packs(), "a pack is told by its id, version and content alone");
    let bytes = bundle_bytes(&with, &bk, 1);
    assert_eq!(read(&bytes).unwrap().map.packs()[0].name.as_deref(), Some("砂漠"));
    assert_eq!((listed(&bytes), listed(&bundle_bytes(&without, &bk, 1))), (while_a_draft("pack-names"), Vec::new()));

    let (mut meta, document) = parts(&bytes);
    assert!(meta["packs"][0].get("name").is_none());
    meta["packs"][0]["name"] = serde_json::json!("砂漠");
    assert!(matches!(read(&rebuild(&meta, &document)), Err(FormatError::Inconsistent { field: "packs" })));

    let long = "a".repeat(65);
    for name in ["", "  ", "two\nlines", "\u{202e}abc", &long] {
        assert!(map(&mut Bookkeeping::default(), named("anna.desert", Some(name))).is_err(), "{name:?}");
    }
    assert!(map(&mut Bookkeeping::default(), named("core", Some("Core"))).is_err(), "the app's own packs are known by their ids");
    let choice = SymbolChoice::Pinned { pack: named("anna.desert", Some("砂漠")), symbol: RefId::new("cactus").unwrap() };
    let xform = fantasymapcraft_doc::Xform { x: 0, y: 0, rotation: 0, scale: fantasymapcraft_doc::object::SCALE_ONE, flip: false };
    let payload = Payload::Instance { choice, xform, area: None, placement: PlacementOverrides::default() };
    assert!(with.with_new_object(CoreKind::WorldTerrain, None, ObjectContent::new("Cactus", payload), &mut bk).is_err(), "it is told once, in the list");
}

/// A fill that goes by its symbols' outlines is listed, beside what else the map uses, and one of before is not; each opens with the way it
/// has. A way there is not is refused.
#[test]
fn a_fill_by_outline_is_listed_for_the_programs_without_it() {
    use fantasymapcraft_doc::Payload;
    let written = |recipe: u32| {
        let mut bk = Bookkeeping::default();
        let map = crate::every_kind(&mut bk);
        let fill = map.objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap();
        let (id, mut content) = (fill.id(), fill.content().clone());
        let Payload::FillArea(area) = &mut content.payload else { unreachable!() };
        area.recipe_version = recipe;
        map.with_object(id, content, &mut bk).map(|map| (bundle_bytes(&map, &bk, 1), map))
    };
    let ((new, map), (old, _)) = (written(2).unwrap(), written(1).unwrap());
    assert_eq!(read(&new).unwrap().map.semantic_hash(), map.semantic_hash());
    assert_eq!((listed(&new), listed(&old)), (while_a_draft("fills-by-outline"), Vec::new()));
    assert_eq!(bundle::format_of(&new).unwrap().raises(&bundle::format_of(&old).unwrap()), bundle::DRAFT);
    assert!(written(0).is_err() && written(3).is_err());
    let (mut meta, document) = parts(&new);
    let at = |to: u32| {
        let mut d: serde_json::Value = serde_json::from_slice(&document).unwrap();
        let fill = d["objects"].as_array_mut().unwrap().iter_mut().find_map(|o| o["content"]["payload"].get_mut("fill_area")).unwrap();
        fill["recipe_version"] = to.into();
        serde_json::to_vec(&d).unwrap()
    };
    if bundle::DRAFT {
        assert_eq!(read(&rebuild(&meta, &at(1))).unwrap_err(), FormatError::Inconsistent { field: "uses" });
    }
    meta.as_object_mut().unwrap().remove("uses");
    assert!(matches!(read(&rebuild(&meta, &at(3))), Err(FormatError::Parse { .. })));
}

/// What can be made again from the map may lie below `extra/` (a later program's picture of it): the map opens as without it,
/// whatever is in it, damaged or not, since it is not read, and is saved without it. It is told by its place alone: anywhere else,
/// under a name that is not plain, too many or too large, it is refused as any entry this version does not know.
#[test]
fn what_is_only_made_from_the_map_shuts_nobody_out() {
    use fantasymapcraft_testkit::newer::with_extras;
    let mut bk = Bookkeeping::default();
    let map = crate::every_kind(&mut bk);
    let bytes = bundle_bytes(&map, &bk, 1);
    let picture = vec![7u8; 100_000];
    let held = with_extras(&bytes, &[("extra/preview.png", &picture), ("extra/by-name_2.json", b"{}")]).unwrap();
    let mut session = Bookkeeping::default();
    let opened = bundle::read(&held, &BundleLimits::default(), Build::Development, &mut session).unwrap();
    assert_eq!(bundle_bytes(&opened.map, &session, 1), bytes, "saved as if they had not been there");
    assert!(!bundle::format_of(&bytes).unwrap().raises(&bundle::format_of(&held).unwrap()), "and written over it unasked");

    // Damage in it, where the archive itself is whole.
    let at = held.windows(40).position(|w| w.starts_with(b"extra/preview.png")).unwrap() + "extra/preview.png".len() + 10;
    let mut damaged = held.clone();
    damaged[at] ^= 0xff;
    assert_eq!(read(&damaged).unwrap().map.semantic_hash(), map.semantic_hash());

    let many: Vec<String> = (0..=bundle::MAX_EXTRAS).map(|n| format!("extra/{n}")).collect();
    let all: Vec<(&str, &[u8])> = many.iter().map(|name| (name.as_str(), b"x".as_slice())).collect();
    assert!(read(&with_extras(&bytes, &all[1..]).unwrap()).is_ok(), "as many as there may be");
    assert!(matches!(read(&with_extras(&bytes, &all).unwrap()), Err(FormatError::NotAMap { .. })), "one more");
    let most = vec![0u8; usize::try_from(bundle::MAX_EXTRA_BYTES).unwrap()];
    assert!(read(&with_extras(&bytes, &[("extra/a", &most)]).unwrap()).is_ok());
    let past = read(&with_extras(&bytes, &[("extra/a", &most), ("extra/b", b"x")]).unwrap());
    assert!(matches!(past, Err(FormatError::TooLarge { .. })), "together too large");
    for name in ["preview.png", "Extra/preview.png", "extras/a", "extra/Preview.png", "extra/a/b", "extra/a%2fb"] {
        assert!(read(&with_extras(&bytes, &[(name, b"x")]).unwrap()).is_err(), "{name}");
    }
}

/// The second number of earlier drafts is read past in a draft's file and in version 0, and is written no more; a final file
/// has none.
#[test]
fn a_drafts_second_number_is_read_past_and_not_written() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let bytes = bundle_bytes(&map, &bk, 1);
    let (meta, document) = parts(&bytes);
    assert!(meta.get("min_reader").is_none());
    let draft = fantasymapcraft_testkit::newer::draft(&bytes).unwrap();
    let mut session = Bookkeeping::default();
    let opened = bundle::read(&draft, &BundleLimits::default(), Build::Development, &mut session).unwrap();
    assert_eq!(parts(&bundle_bytes(&opened.map, &session, 1)).0, meta);
    // The programs of those drafts do not open a file without it.
    assert!(bundle::format_of(&bytes).unwrap().raises(&bundle::format_of(&draft).unwrap()));
    let mut last = meta.clone();
    (last["min_reader"], last["unstable"]) = (1.into(), false.into());
    assert!(matches!(read(&rebuild(&last, &document)), Err(FormatError::NotAMap { .. })));
}

/// A map saved during development, in version 0, still opens, and is saved in this version.
#[test]
fn a_version_0_map_opens_and_is_saved_in_this_version() {
    let mut bk = Bookkeeping::default();
    let map = crate::every_kind(&mut bk);
    let (mut meta, document) = parts(&bundle_bytes(&map, &bk, 1));
    (meta["version"], meta["min_reader"], meta["unstable"]) = (0.into(), 0.into(), true.into());
    let old = rebuild(&meta, &document);
    let mut session = Bookkeeping::default();
    let opened = bundle::read(&old, &BundleLimits::default(), Build::Development, &mut session).unwrap();
    assert_eq!(opened.map.semantic_hash(), map.semantic_hash());
    let again = bundle_bytes(&opened.map, &session, 1);
    let (saved, _) = parts(&again);
    assert_eq!(saved["version"], bundle::VERSION);
    // Which a program of its time does not open.
    let (was, is) = (bundle::format_of(&old).unwrap(), bundle::format_of(&again).unwrap());
    let written = FileFormat::written(&opened.map);
    assert!(!is.raises(&written) && !written.raises(&is), "it is what this version writes");
    assert!(is.raises(&was) && !is.raises(&is) && !was.raises(&is));

    let meta = serde_json::to_vec(&meta).unwrap();
    let entries = [Entry::stored("mimetype", MIMETYPE.as_bytes()), Entry::stored("meta.json", &meta), Entry::deflated("document.json", &document)];
    let packed = zip::write(&entries, &BundleLimits::default()).unwrap();
    assert!(matches!(read(&packed), Err(FormatError::NotAMap { .. })), "version 0 never deflated its document");
}

/// A map from before the map's type was chosen opens as the map it is, and is saved with the type of today: the same file but for
/// that. A program of its time does not open the new one, so it is not written over unasked.
#[test]
fn a_map_with_the_former_type_opens_and_is_saved_with_the_new_one() {
    let mut bk = Bookkeeping::default();
    let map = crate::every_kind(&mut bk);
    let bytes = bundle_bytes(&map, &bk, 1);
    let last_week = fantasymapcraft_testkit::newer::former_type(&bytes).unwrap();
    let version_0 = fantasymapcraft_testkit::newer::former_type(&fantasymapcraft_testkit::newer::older(&bytes).unwrap()).unwrap();
    for former in [last_week, version_0] {
        assert!(!former.windows(MIMETYPE.len()).any(|w| w == MIMETYPE.as_bytes()));
        let mut session = Bookkeeping::default();
        let opened = bundle::read(&former, &BundleLimits::default(), Build::Development, &mut session).unwrap();
        assert_eq!(opened.map.semantic_hash(), map.semantic_hash());
        assert_eq!(bundle_bytes(&opened.map, &session, 1), bytes);
        let (was, is) = (bundle::format_of(&former[..2048]).unwrap(), bundle::format_of(&bytes).unwrap());
        assert!(is.raises(&was) && !was.raises(&was) && !was.raises(&is));
        assert!(bundle::is_map_file(&former[..200]), "no picture is written over it");
    }

    // With what a later program says in it, it is refused as that program's.
    let later = fantasymapcraft_testkit::newer::former_type(&fantasymapcraft_testkit::newer::file(&bytes).unwrap()).unwrap();
    assert_eq!(read(&later).unwrap_err().to_string(), fantasymapcraft_testkit::newer::SAYS);
    // The former type is one of files marked `unstable`.
    let (mut meta, document) = parts(&bytes);
    meta["unstable"] = false.into();
    assert!(matches!(read(&typed(FORMER_MIMETYPE, &meta, &document)), Err(FormatError::NotAMap { .. })));
}

/// Any other type is no map's, however near to one of the two, though all else in the file is a map's.
#[test]
fn a_file_of_any_other_type_is_no_map() {
    let mut bk = Bookkeeping::default();
    let (mut meta, document) = parts(&bundle_bytes(&world(&mut bk), &bk, 1));
    meta["unstable"] = true.into();
    let near = |ours: &str| [ours.to_uppercase(), ours.replace("fantasymapcraft", "fantasymapcrafs"), format!("{ours}\n"), ours[..ours.len() - 1].to_owned()];
    let others = near(MIMETYPE).into_iter().chain(near(FORMER_MIMETYPE)).chain(["application/zip".to_owned(), String::new()]);
    for other in others {
        let file = typed(&other, &meta, &document);
        assert!(matches!(read(&file), Err(FormatError::NotAMap { .. })), "{other:?}");
        assert!(!bundle::is_map_file(&file) && bundle::format_of(&file).is_none() && bundle::needs_newer(&file).is_none(), "{other:?}");
    }
    assert!([MIMETYPE, FORMER_MIMETYPE].iter().all(|ours| read(&typed(ours, &meta, &document)).is_ok()));
}

/// #175: a group's layers lay apart in a draft of the format, where one was added to it below others. Such a file opens with them
/// together and says which they were; a journal's checkpoint is left as it is, for the patches after it; and none is written so.
#[test]
fn a_drafts_groups_that_lie_apart_are_put_together_and_never_written_so() {
    use fantasymapcraft_doc::CoreKind::WorldLand;
    let mut bk = Bookkeeping::default();
    let mut map = Map::new(meta(MapKind::World), &mut bk).unwrap();
    let mut group = None;
    for (name, inside) in [("Isles", false), ("North", true), ("Shoals", false), ("South", true)] {
        let (next, id) = map.with_new_node(WorldLand, group.filter(|_| inside), name, name == "Isles", &mut bk).unwrap();
        group = group.or(Some(id));
        map = if name == "Isles" { next } else { next.with_new_object(WorldLand, Some(id), crate::land(&mut bk, 0, 64), &mut bk).unwrap().0 };
    }
    let refused = bundle::write(&map, &bk, Seq::new(1), &stamp(), &BundleLimits::default(), Build::Development).unwrap_err();
    assert_eq!(refused, FormatError::Doc(fantasymapcraft_doc::DocError::GroupApart { id: group.unwrap() }));

    let names = |m: &Map| m.layer(WorldLand).unwrap().nodes.iter().skip(1).map(|n| n.name.clone()).collect::<Vec<_>>();
    let (whole, _) = map.with_groups_together();
    assert_ne!(names(&whole), names(&map));
    let place = |name: &str| whole.layer(WorldLand).unwrap().nodes.iter().position(|n| n.name == name).unwrap();
    let order = [0, place("Isles"), place("North"), place("Shoals"), place("South")];
    let file = fantasymapcraft_testkit::newer::with_order(&bundle_bytes(&whole, &bk, 1), "world.land", &order).unwrap();
    let opened = read(&file).unwrap();
    assert_eq!(names(&opened.map), names(&whole));
    assert_eq!(opened.gathered.iter().map(|g| (g.name.as_str(), g.seen)).collect::<Vec<_>>(), [("Isles", true)]);
    let left = bundle::read_checkpoint(&file, &BundleLimits::default(), Build::Development, &mut Bookkeeping::default()).unwrap();
    assert_eq!(names(&left.map), names(&map));
}

/// What nothing used was taken out of the draft (docs/map-format.md §5.7). A file from before opens without it and is else the map it was; written
/// again it has none of it, and lists that the programs before cannot read it. In a file of a final version it is a field nobody knows, and
/// so it is for a program that reads no drafts.
#[test]
fn a_drafts_file_opens_without_the_fields_that_are_gone() {
    // Written by the code before (fbbe13d6): `world-more` of `testkit`'s golden maps, which had them all.
    let bytes = include_bytes!("fixtures/unused-before.fmap");
    let (meta, document) = parts(bytes);
    let mut d: Value = serde_json::from_slice(&document).unwrap();
    assert!(d["settings"].as_object_mut().unwrap().remove("tooth").is_some());
    assert!(d["paper"].as_object_mut().unwrap().remove("frame").is_some());
    let objects = d["objects"].as_array_mut().unwrap();
    let before = objects.len();
    objects.retain(|o| o.pointer("/content/payload/decoration/compass").is_none());
    assert_eq!(objects.len(), before - 1);
    let mut channels = 0;
    for run in objects.iter_mut().filter_map(|o| o.pointer_mut("/content/payload/painted/painted/base/runs")).flat_map(|r| r.as_array_mut().unwrap()) {
        let Some(Value::Array(of)) = run.get_mut("channels") else { continue };
        channels += of.len();
        of.retain(|c| c["output"] == "roughness");
        channels -= of.len();
    }
    assert_eq!(channels, 5);

    let opened = read(bytes).unwrap();
    let without = serde_json::from_value::<fantasymapcraft_doc::LoadedMap>(d).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    assert_eq!(opened.map.semantic_hash(), without.semantic_hash());

    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(opened.floors.id_floor);
    let (now, text) = parts(&bundle_bytes(&opened.map, &bk, 1));
    let text = String::from_utf8(text).unwrap();
    assert!(["\"tooth\"", "\"wear\"", "\"nib_angle\"", "\"compass\":{"].iter().all(|w| !text.contains(w)));
    assert_eq!(now.get("uses").is_some_and(|u| u.to_string().contains("short-settings")), bundle::DRAFT);

    let mut last = meta;
    last["unstable"] = false.into();
    let refused = |build| bundle::read(&rebuild(&last, &document), &BundleLimits::default(), build, &mut Bookkeeping::default()).is_err();
    assert!(refused(Build::Development) && refused(Build::Release));
}

/// Reading a draft without what is gone lets nothing else by: what was damage in its file still is, a field given twice, a name nobody knows, a
/// thing that is gone in another place or of another form than it had, or twice.
#[test]
fn damage_in_a_drafts_file_is_not_stepped_over() {
    let bytes = include_bytes!("fixtures/unused-before.fmap");
    let (meta, document) = parts(bytes);
    let text = String::from_utf8(document).unwrap();
    let with = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        rebuild(&meta, text.replacen(from, to, 1).as_bytes())
    };
    assert!(read(&with("\"tooth\"", "\"tooth\"")).is_ok(), "as it is, it opens");
    let tooth = &text[text.find("\"tooth\"").unwrap()..];
    let tooth = &tooth[..tooth.find('}').unwrap() + 1];
    let twice = |what: &str| format!("{what},{what}");
    let cases = [
        ("a setting twice", with("\"clip_to_paper\":true", &twice("\"clip_to_paper\":true"))),
        ("the grain twice", with(tooth, &twice(tooth))),
        ("a grain of another form", with(tooth, "\"tooth\":7")),
        ("a grain with more in it", with(tooth, &tooth.replacen('{', "{\"depth\":1,", 1))),
        ("a grain in the paper", with("\"preset\"", &format!("{tooth},\"preset\""))),
        ("a frame that names nothing", with("\"frame\":{\"id\":\"frame.plain\"", "\"frame\":{\"id\":\"\"")),
        ("a setting nobody knows", with("\"clip_to_paper\"", "\"gloss\":1,\"clip_to_paper\"")),
        ("a channel nobody knows", with("\"output\":\"nib_angle\"", "\"output\":\"glow\"")),
        ("a channel by the reader's own name", with("\"output\":\"nib_angle\"", "\"output\":\"draft:glow\"")),
        ("a channel twice", with("\"output\":\"nib_angle\"", "\"output\":\"load\"")),
        ("a compass with a field twice", with("\"compass\":{", "\"compass\":{\"xform\":{},")),
        ("a field of an object twice", with("\"locked\":false,\"name\":\"ornament.compass", "\"locked\":false,\"locked\":false,\"name\":\"ornament.compass")),
    ];
    for (what, file) in cases {
        assert!(read(&file).is_err(), "{what} is refused");
    }
    // A map that has none of it is not read otherwise than any: the name that only the reader gives is no name.
    let (meta, now) = parts(&bundle_bytes(&read(bytes).unwrap().map, &Bookkeeping::default(), 1));
    let now = String::from_utf8(now).unwrap().replacen("\"output\":\"roughness\"", "\"output\":\"draft:load\"", 1);
    assert!(now.contains("draft:load") && read(&rebuild(&meta, now.as_bytes())).is_err());
}

/// A saved map is smaller than a checkpoint of it, and both open as the same map.
#[test]
fn a_saved_map_and_its_checkpoint_hold_the_same_map() {
    let mut bk = Bookkeeping::default();
    let map = crate::every_kind(&mut bk);
    let saved = bundle_bytes(&map, &bk, 1);
    let checkpoint = bundle::write_checkpoint(&map, &bk, Seq::new(1), &stamp(), &BundleLimits::default(), Build::Development).unwrap();
    assert!(saved.len() < checkpoint.len() / 2, "{} {}", saved.len(), checkpoint.len());
    assert_eq!(parts(&saved), parts(&checkpoint));
    assert_eq!(read(&checkpoint).unwrap().map.semantic_hash(), read(&saved).unwrap().map.semantic_hash());
    assert_eq!(zip::unpacked_size(&saved, &BundleLimits::default()).unwrap(), checkpoint.len() as u64, "what it takes unpacked");

    // Where only the saved map fits the archive limit, its checkpoint is the same file.
    let entries: usize = zip::read(&saved, &BundleLimits::default()).unwrap().iter().map(|e| e.data.len()).sum();
    let tight = BundleLimits::new(entries as u64, 3, entries as u64, entries as u64).unwrap();
    assert_eq!(bundle::write_checkpoint(&map, &bk, Seq::new(1), &stamp(), &tight, Build::Development).unwrap(), saved);
}

#[test]
fn the_summary_must_agree_with_the_document() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let (meta, document) = parts(&bundle_bytes(&map, &bk, 1));
    let other_id = serde_json::to_value(fantasymapcraft_base::MapId::from_bytes([9; 16])).unwrap();
    for (field, value) in [("map_id", other_id), ("title", Value::from("Elsewhere")), ("kind", "city".into()), ("packs", Value::Array(Vec::new()))] {
        let mut changed = meta.clone();
        changed[field] = value;
        assert!(matches!(read(&rebuild(&changed, &document)), Err(FormatError::Inconsistent { .. })), "{field}");
    }
    // A floor at or below an id the map uses would hand that id out again.
    let mut low = meta.clone();
    low["id_floor"] = 2.into();
    assert_eq!(read(&rebuild(&low, &document)).unwrap_err(), FormatError::Inconsistent { field: "id_floor" });
}

#[test]
fn limits_and_stamps_are_checked_when_made() {
    assert!(BundleLimits::new(1 << 20, 3, 1 << 10, 1 << 16).is_ok());
    for (archive, entries, entry, total) in [(0, 3, 1, 1), (1 << 31, 3, 1, 1), (100, 0, 1, 1), (100, 65, 1, 1), (100, 3, 50, 40), (100, 3, 1, 200)] {
        assert!(BundleLimits::new(archive, entries, entry, total).is_err(), "{archive} {entries} {entry} {total}");
    }
    assert!(fantasymapcraft_format::Stamp::new("", 0, 0).is_err());
    assert!(fantasymapcraft_format::Stamp::new("1.0 beta", 0, 0).is_err());
    assert!(fantasymapcraft_format::Stamp::new("x".repeat(65), 0, 0).is_err());
}

/// Whatever the writer accepts, the reader with the same limits reads back; whatever the reader
/// would refuse, the writer refuses first. Swept across every cap's edge.
#[test]
fn the_writer_refuses_exactly_what_the_reader_with_the_same_limits_would_refuse() {
    let roomy = BundleLimits::new(1 << 20, 16, 1 << 19, 1 << 20).unwrap();
    let (a, b) = (vec![1u8; 300], vec![2u8; 200]);
    let entries = [Entry::stored("a", &a), Entry::stored("b/c", &b)];
    let bytes = zip::write(&entries, &roomy).unwrap();
    let len = bytes.len() as u64;
    let edges = |n: u64| [n - 1, n, n + 1];
    let mut accepted = 0;
    for archive in edges(len) {
        for count in [1, 2, 3] {
            for entry in edges(300) {
                for total in edges(500) {
                    let Ok(limits) = BundleLimits::new(archive, count, entry, total) else { continue };
                    let written = zip::write(&entries, &limits);
                    let read = zip::read(&bytes, &limits);
                    assert_eq!(written.is_ok(), read.is_ok(), "{limits:?}: write {written:?}, read {:?}", read.map(|e| e.len()));
                    if let Ok(w) = written {
                        assert_eq!(w, bytes, "{limits:?}: the same bytes under any limits that admit them");
                        accepted += 1;
                    }
                }
            }
        }
    }
    assert!(accepted > 0, "some limits admit the archive");

    // The same for a whole bundle, around its document's size.
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let bytes = bundle_bytes(&map, &bk, 5);
    let document = zip::read(&bytes, &BundleLimits::default()).unwrap()[2].data.len() as u64;
    let roomy = 2 * document;
    for entry in edges(document) {
        let limits = BundleLimits::new(roomy, 3, entry, roomy).unwrap();
        let written = bundle::write(&map, &bk, Seq::new(5), &stamp(), &limits, Build::Development);
        let read = bundle::read(&bytes, &limits, Build::Development, &mut Bookkeeping::default());
        assert_eq!(written.is_ok(), read.is_ok(), "document cap {entry} for a document of {document} bytes");
    }
}

/// A map can hold ids its bookkeeping did not hand out (a paper sheet made with other
/// bookkeeping); the floor written is past them, so the file reads back.
#[test]
fn a_map_with_ids_past_its_bookkeeping_writes_a_floor_past_them() {
    let mut bk = Bookkeeping::default();
    let map = Map::new(meta(MapKind::World), &mut bk).unwrap();
    let mut elsewhere = Bookkeeping::default();
    elsewhere.ids.raise_floor(10_000);
    let sheet = crate::paper(&mut elsewhere);
    let map = map.with_paper(Some(sheet.clone())).unwrap();
    for (case, session) in [("its own bookkeeping", bk.clone()), ("stale bookkeeping", Bookkeeping::default())] {
        let bytes = bundle_bytes(&map, &session, 1);
        let opened = read(&bytes).unwrap_or_else(|e| panic!("{case}: {e}"));
        assert!(opened.floors.id_floor > sheet.id.raw(), "{case}");
        assert_eq!(opened.map.semantic_hash(), map.semantic_hash(), "{case}");
    }
}

/// #213: an id a payload names (an instance's fill, a realm's parent, a fill area's source object
/// or layer) that a file's floor is not past would be handed out to a new object or layer, which
/// would then silently become that fill, parent or source. The writer writes a floor past every
/// name, and the reader refuses a hand-edited floor at or below one, as it does for an id the map
/// uses.
#[test]
fn a_floor_not_past_an_id_a_payload_names_is_refused_and_never_written() {
    use fantasymapcraft_doc::{CoreKind, FillSource, LayerId, ObjectContent, Payload, SourceRef, SourceRole};
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let mut elsewhere = Bookkeeping::default();
    elsewhere.ids.raise_floor(bk.ids.floor() + 100);
    let gone = elsewhere.ids.allocate().unwrap();
    let realm = |parent| {
        let [.., (_, mut realm), _] = crate::lines_and_labels(gone);
        if let Payload::Realm(r) = &mut realm.payload {
            r.parent = Some(parent);
        }
        realm
    };
    let source = |of| {
        let mut fill = crate::fill_area(0, 8192);
        if let Payload::FillArea(f) = &mut fill.payload {
            f.sources = vec![FillSource { role: SourceRole::Avoid, of }];
        }
        fill
    };
    let cases: [(&str, CoreKind, ObjectContent); 4] = [
        ("an instance's fill", CoreKind::WorldTerrain, crate::instance(100, Some((gone, 0)))),
        ("a realm's parent", CoreKind::WorldRealms, realm(gone)),
        ("a fill area's source object", CoreKind::WorldTerrain, source(SourceRef::Object(gone))),
        ("a fill area's source layer", CoreKind::WorldTerrain, source(SourceRef::Layer(LayerId(gone)))),
    ];
    for (case, core, content) in cases {
        let mut named_bk = bk.clone();
        let (named, _) = map.with_new_object(core, None, content, &mut named_bk).unwrap();
        assert!(named_bk.ids.floor() <= gone.raw(), "{case}: the session's own floor is not past the name");
        let bytes = bundle_bytes(&named, &named_bk, 1);
        let (meta, document) = parts(&bytes);
        assert!(meta["id_floor"].as_u64().unwrap() > gone.raw(), "{case}: the floor written is past the name");
        let mut session = Bookkeeping::default();
        let opened = bundle::read(&bytes, &BundleLimits::default(), Build::Development, &mut session).unwrap();
        let (_, id) = opened.map.with_new_node(CoreKind::WorldTerrain, None, "New", true, &mut session).unwrap();
        assert!(id.0 > gone, "{case}: a new layer is never the name");
        let mut low = meta.clone();
        low["id_floor"] = gone.raw().into();
        assert_eq!(read(&rebuild(&low, &document)).unwrap_err(), FormatError::Inconsistent { field: "id_floor" }, "{case}");
    }
}

/// A refused file leaves the session's bookkeeping as it was, even when it claims a floor near the
/// end of the id range; a floor past that range is refused.
#[test]
fn a_refused_open_leaves_the_session_unchanged() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let bytes = bundle_bytes(&map, &bk, 1);
    let (meta, document) = parts(&bytes);
    let mut session = Bookkeeping::default();
    session.ids.raise_floor(5);

    let mut lying = meta.clone();
    lying["id_floor"] = (u64::MAX >> 2).into();
    lying["title"] = "Another title".into();
    let refused = bundle::read(&rebuild(&lying, &document), &BundleLimits::default(), Build::Development, &mut session);
    assert_eq!(refused.unwrap_err(), FormatError::Inconsistent { field: "title" });
    assert_eq!(session.ids.floor(), 5, "the refused open changed nothing");

    let mut beyond = meta.clone();
    beyond["id_floor"] = u64::MAX.into();
    assert_eq!(read(&rebuild(&beyond, &document)).unwrap_err(), FormatError::Inconsistent { field: "id_floor" });

    // The same session then opens a good file and edits it.
    let opened = bundle::read(&bytes, &BundleLimits::default(), Build::Development, &mut session).unwrap();
    let content = crate::land(&mut session, 50_000, 64);
    let edited = opened.map.with_new_object(fantasymapcraft_doc::CoreKind::WorldLand, None, content, &mut session);
    assert!(edited.is_ok(), "{edited:?}");
}

/// This build reads files of a version in development only if it is a development build, and writes this version's unless
/// that is in development and it is not: run under `cargo test --release`, this is the release build's refusal.
#[test]
fn this_build_reads_format_0_only_if_it_is_a_development_build() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let written = bundle::write(&map, &bk, Seq::new(1), &stamp(), &BundleLimits::default(), Build::CURRENT);
    assert_eq!(written.is_ok(), cfg!(debug_assertions) || !bundle::DRAFT);
    assert_eq!(written.is_ok(), bundle::SAVES);

    // A valid bundle made without the writer (which a release build refuses to run): read with
    // either policy, a release build refuses it as unstable; a development build reads it with
    // the development policy only.
    let meta = serde_json::json!({
        "format": "fantasymapcraft.map", "version": 0, "min_reader": 0, "unstable": true,
        "app_version": "0.1.0-dev", "created": 0, "modified": 0,
        "map_id": map.meta().id, "kind": "world", "title": map.meta().title, "packs": map.packs(),
        "seq_high_water": 1, "id_floor": bk.ids.floor(),
    });
    let bytes = rebuild(&meta, &serde_json::to_vec(&map).unwrap());
    let read = |build| bundle::read(&bytes, &BundleLimits::default(), build, &mut Bookkeeping::default()).map(|o| o.map.semantic_hash());
    assert_eq!(read(Build::Release).unwrap_err(), FormatError::Unstable);
    if cfg!(debug_assertions) {
        assert_eq!(read(Build::Development).unwrap(), map.semantic_hash());
    } else {
        assert_eq!(read(Build::Development).unwrap_err(), FormatError::Unstable, "a release build refuses even when asked for development");
    }
}

/// The same of a map with the former type, whichever version it says it is.
#[test]
fn this_build_reads_the_former_type_only_if_it_is_a_development_build() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let document = serde_json::to_vec(&map).unwrap();
    for version in 0..=bundle::VERSION {
        let meta = serde_json::json!({
            "format": "fantasymapcraft.map", "version": version, "unstable": true,
            "app_version": "0.1.0-dev", "created": 0, "modified": 0,
            "map_id": map.meta().id, "kind": "world", "title": map.meta().title, "packs": map.packs(),
            "seq_high_water": 1, "id_floor": bk.ids.floor(),
        });
        let bytes = typed(FORMER_MIMETYPE, &meta, &document);
        let read = |build| bundle::read(&bytes, &BundleLimits::default(), build, &mut Bookkeeping::default()).map(|o| o.map.semantic_hash());
        assert_eq!(read(Build::Release).unwrap_err(), FormatError::Unstable);
        let here = if cfg!(debug_assertions) { Ok(map.semantic_hash()) } else { Err(FormatError::Unstable) };
        assert_eq!(read(Build::Development), here, "version {version}");
        assert!(bundle::is_map_file(&bytes), "somebody's map in every build");
    }
}

/// The writer refuses an entry past its cap while serializing it; the reader refuses what the
/// summary says about itself before it parses the document.
#[test]
fn caps_and_summary_checks_come_before_the_document_is_built_or_parsed() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let tight = BundleLimits::new(1 << 20, 3, 1024, 1 << 20).unwrap();
    let written = bundle::write(&map, &bk, Seq::new(1), &stamp(), &tight, Build::Development);
    assert_eq!(written.unwrap_err(), FormatError::TooLarge { what: "document.json", max: 1024 });

    // With a document that does not parse, the summary's own faults are what is reported.
    let (meta, _) = parts(&bundle_bytes(&map, &bk, 1));
    let garbage = b"{ not json";
    for (field, value, expected) in [
        ("id_floor", serde_json::Value::from(u64::MAX), FormatError::Inconsistent { field: "id_floor" }),
        ("app_version", "".into(), FormatError::OutOfRange { field: "app_version" }),
        ("title", "t".repeat(2000).into(), FormatError::Inconsistent { field: "title" }),
    ] {
        let mut bad = meta.clone();
        bad[field] = value;
        assert_eq!(read(&rebuild(&bad, garbage)).unwrap_err(), expected, "{field}");
    }
    assert!(matches!(read(&rebuild(&meta, garbage)), Err(FormatError::Parse { entry: "document.json", .. })), "then the document");
}

#[test]
fn route_curves_survive_bundles_and_patches_while_legacy_routes_stay_absent() {
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_doc::{CoreKind, Line, LineEnd, LineShape, ObjectContent, Payload, RouteClass, RouteCurve, RouteStyle};
    use fantasymapcraft_format::Patch;
    use fantasymapcraft_geom::GridPoint;
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let content = |curve| {
        ObjectContent::new(
            "Road",
            Payload::Line(Line {
                shape: LineShape::Route { class: RouteClass::Road, style: RouteStyle { casing_mu: 1.6, fill_mu: 1.0, dash: None }, curve },
                steps: vec![GridPoint::new(0, 0), GridPoint::new(1024, 1024), GridPoint::new(2048, 0)],
                seed: Seed(5),
                ends: [LineEnd::Free; 2],
                junctions: vec![],
                houses: None,
                bridges: None,
            }),
        )
    };
    let (map, id) = map.with_new_object(CoreKind::WorldPlaces, None, content(None), &mut bk).unwrap();
    for curve in [None, Some(RouteCurve::Smooth), Some(RouteCurve::Straight)] {
        let updated = map.with_object(id, content(curve), &mut bk).unwrap();
        let bytes = bundle_bytes(&updated, &bk, 7);
        let mut loaded_bk = Bookkeeping::default();
        let loaded = bundle::read(&bytes, &BundleLimits::default(), Build::Development, &mut loaded_bk).unwrap();
        assert_eq!(loaded.map.semantic_hash(), updated.semantic_hash());
        assert_eq!(bundle_bytes(&loaded.map, &loaded_bk, 7), bytes);
        let Payload::Line(l) = loaded.map.object(id).unwrap().payload() else { panic!() };
        assert!(matches!(l.shape, LineShape::Route { curve: actual, .. } if actual == curve));
        let patch = Patch::ObjectReplace { id, content: content(curve) };
        let encoded = patch.encode(Build::Development).unwrap();
        assert_eq!(Patch::decode(&encoded, Build::Development).unwrap().encode(Build::Development).unwrap(), encoded);
        assert_eq!(String::from_utf8_lossy(&encoded).contains("\"curve\""), curve.is_some());
    }
}

#[test]
fn optional_map_scale_survives_bundle_and_settings_patch_without_changing_legacy_bytes() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let before = bundle_bytes(&map, &bk, 7);
    let legacy = read(&before).unwrap();
    assert_eq!(legacy.map.semantic_hash(), map.semantic_hash());
    assert_eq!(bundle_bytes(&legacy.map, &bk, 7), before);
    let mut settings = map.settings().clone();
    settings.content_scale = Some(40.0);
    let scaled = map.with_settings(settings.clone()).unwrap();
    let bytes = bundle_bytes(&scaled, &bk, 7);
    assert_ne!(bytes, before);
    assert_eq!(read(&bytes).unwrap().map.semantic_hash(), scaled.semantic_hash());
    let patch = fantasymapcraft_format::Patch::Settings { settings };
    let encoded = patch.encode(Build::Development).unwrap();
    let decoded = fantasymapcraft_format::Patch::decode(&encoded, Build::Development).unwrap();
    assert_eq!(decoded, patch);
    assert_eq!(decoded.apply(Some(&map), &mut bk).unwrap().semantic_hash(), scaled.semantic_hash());
}

#[test]
fn optional_map_distance_survives_bundle_and_settings_patch_while_absent_omits_it() {
    use fantasymapcraft_doc::MapDistance;
    use fantasymapcraft_format::{Patch, diff};
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let before = bundle_bytes(&map, &bk, 7);
    let (_, doc) = parts(&before);
    assert!(!String::from_utf8_lossy(&doc).contains("\"distance\""), "a map without distance writes no such field");
    let mut settings = map.settings().clone();
    settings.distance = Some(std::sync::Arc::new(MapDistance { unit: "leagues".into(), per_mu: 0.25 }));
    let measured = map.with_settings(settings.clone()).unwrap();
    let bytes = bundle_bytes(&measured, &bk, 7);
    let opened = read(&bytes).unwrap().map;
    assert_eq!(opened.settings().distance, measured.settings().distance);
    assert_eq!(opened.semantic_hash(), measured.semantic_hash());
    assert_eq!(bundle_bytes(&opened, &bk, 7), bytes);
    let patch = Patch::Settings { settings };
    let encoded = patch.encode(Build::Development).unwrap();
    let decoded = Patch::decode(&encoded, Build::Development).unwrap();
    assert_eq!(decoded, patch);
    assert_eq!(decoded.apply(Some(&map), &mut bk).unwrap().semantic_hash(), measured.semantic_hash());
    let mut back = opened;
    for patch in diff(&back, &map).unwrap() {
        back = patch.apply(Some(&back), &mut bk).unwrap();
    }
    assert_eq!(back.semantic_hash(), map.semantic_hash());
    assert_eq!(bundle_bytes(&back, &bk, 7), before);
}

#[test]
fn layer_and_group_sizes_round_trip_through_bundle_patch_and_undo() {
    use fantasymapcraft_doc::CoreKind;
    use fantasymapcraft_format::{Patch, diff};
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let (map, group) = map.with_new_node(CoreKind::WorldTerrain, None, "Group", true, &mut bk).unwrap();
    let (map, layer) = map.with_new_node(CoreKind::WorldTerrain, Some(group), "Layer", false, &mut bk).unwrap();
    let bytes = bundle_bytes(&map, &bk, 7);
    let loaded = read(&bytes).unwrap().map;
    assert_eq!(bundle_bytes(&loaded, &bk, 7), bytes);
    assert_eq!(loaded.semantic_hash(), map.semantic_hash());
    let mut scaled = map.clone();
    for id in [group, layer] {
        let patch = Patch::NodeSizeMultiplier { id, scale: Some(2.0) };
        let encoded = patch.encode(Build::Development).unwrap();
        scaled = Patch::decode(&encoded, Build::Development).unwrap().apply(Some(&scaled), &mut bk).unwrap();
    }
    assert_ne!(scaled.semantic_hash(), map.semantic_hash());
    let opened = read(&bundle_bytes(&scaled, &bk, 8)).unwrap().map;
    assert_eq!(opened.semantic_hash(), scaled.semantic_hash());
    let mut undo = opened;
    for patch in diff(&undo, &map).unwrap() {
        undo = patch.apply(Some(&undo), &mut bk).unwrap();
    }
    assert_eq!(undo.semantic_hash(), map.semantic_hash());
    assert_eq!(bundle_bytes(&undo, &bk, 7), bytes);
}

/// R4 K1: a partial look (colours from another pack's look, with map overrides) and a land's
/// style overrides survive a bundle written and read back to its bytes; the patches back to the
/// map without them and forward again give each map whole, and the bundle's bytes.
#[test]
fn a_partial_look_and_style_overrides_round_trip_through_bundle_patch_and_undo() {
    use fantasymapcraft_doc::{LookGroup, LookOverrides, MapLook, ObjectContent, PackItemRef, PackRef, RefId, RoleColour, StyleOverrides};
    use fantasymapcraft_format::diff;
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let id = |s: &str| RefId::new(s).unwrap();
    let packs: Vec<PackRef> = map.packs().iter().cloned().chain([PackRef { id: id("other-kit"), version: 1, content_hash: [6; 32], name: None }]).collect();
    let partial = MapLook {
        overrides: LookOverrides { colours: vec![RoleColour { role: id("sea"), rgba: [10, 60, 90, 255] }], grid_opacity: None, outlines: Vec::new() },
        ..map.look().with_group(LookGroup::Colours, Some(PackItemRef { pack: id("other-kit"), id: id("sepia") }))
    };
    let island = map.objects().iter().next().unwrap().id();
    let style = StyleOverrides { colours: vec![RoleColour { role: id("ink"), rgba: [120, 0, 0, 255] }] };
    let looked = map.with_look(partial, packs).unwrap();
    let looked = looked.with_object(island, ObjectContent { style, ..looked.object(island).unwrap().content().clone() }, &mut bk).unwrap();
    let bytes = bundle_bytes(&looked, &bk, 7);
    let opened = read(&bytes).unwrap().map;
    assert_eq!(opened.look(), looked.look());
    assert_eq!(opened.object(island).unwrap().content(), looked.object(island).unwrap().content());
    assert_eq!(bundle_bytes(&opened, &bk, 7), bytes);
    for (from, to) in [(&opened, &map), (&map, &opened)] {
        let mut at = from.clone();
        for patch in diff(from, to).unwrap() {
            at = patch.apply(Some(&at), &mut bk).unwrap();
        }
        assert_eq!(at.semantic_hash(), to.semantic_hash());
        assert_eq!(at.look(), to.look(), "every group as it was");
    }
}

#[test]
fn a_floor_behind_only_generation_history_is_repaired_but_live_damage_is_refused() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let (meta, document) = parts(&bundle_bytes(&map, &bk, 1));
    let mut document: Value = serde_json::from_slice(&document).unwrap();
    document["records"] = serde_json::json!([{"recipe":"world.continents","recipe_version":1,"seed":17,"params":[],"packs":[],"outputs":[9000]}]);
    let bytes = rebuild(&meta, &serde_json::to_vec(&document).unwrap());
    let opened = read(&bytes).unwrap();
    assert!(opened.floors.id_floor > 9000, "historical references reserve ids too");
    let written = bundle_bytes(&opened.map, &Bookkeeping::default(), 1);
    assert!(parts(&written).0["id_floor"].as_u64().unwrap() > 9000);
    let mut damaged = meta;
    damaged["id_floor"] = 1.into();
    assert!(matches!(read(&rebuild(&damaged, &serde_json::to_vec(&document).unwrap())), Err(FormatError::Inconsistent { field: "id_floor" })));
}
