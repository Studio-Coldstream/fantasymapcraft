//! The golden maps (R8 F1d, F2): files a released version wrote, read and drawn by this one, and what they are made of.

use std::collections::BTreeSet;

use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_engine::{Authority, Caller, Session};
use fantasymapcraft_format::{bundle, schema};
use fantasymapcraft_pack::{Pack, PackLimits};
use fantasymapcraft_testkit::coverage::Coverage;
use fantasymapcraft_testkit::golden::{
    self, Golden, LIST, alike, entries, folder, made, name_of, opened, picture_files, pictures, pictures_now, pictures_with, png, reach, reads, reads_file,
    recovery, saved, written,
};
use fantasymapcraft_tools::packs::{host_look, host_packs};
use serde_json::{Value, json};

/// The two JSON entries of a map file, as the schema has them.
fn both(bytes: &[u8]) -> Value {
    let [meta, document] = entries(bytes).unwrap().map(|text| serde_json::from_str::<Value>(&text).unwrap());
    json!({ "meta.json": meta, "document.json": document })
}

/// Whether a map file fits the written schema of one.
fn fits(bytes: &[u8]) -> Result<(), String> {
    fantasymapcraft_testkit::validate(&schema::schema(), &both(bytes))
}

/// The golden maps' files that `folder` lists, and of `name` its whole set beside it, are what was written: each is the file it was, opens as the
/// map and the plain JSON it was and looks as it did, and so does the file this program makes of it.
fn check_maps(folder: &std::path::Path) {
    let read = |file: &str| std::fs::read(folder.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    for (file, was) in golden::list::<Golden>(folder, LIST).unwrap() {
        let shots = picture_files(&file);
        let (bytes, plain, before) = (read(&file), read(&reads_file(&file)), shots.iter().map(|f| read(f)).collect::<Vec<_>>());
        let plain = String::from_utf8(plain).unwrap().replace("\r\n", "\n");
        let now = Golden::of(&bytes, &plain, &before).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(now, was, "{file} is another file or map now, or is drawn with other fonts");
        fits(&bytes).unwrap_or_else(|e| panic!("{file}: {e}"));
        let as_json = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        assert!(as_json(&reads(&bytes).unwrap()) == as_json(&plain), "{file} reads as something else than {}", reads_file(&file));
        let map = opened(&bytes).unwrap().map;
        let drawn = pictures(name_of(&file), map.clone()).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(drawn.len(), before.len(), "{file}");
        for ((shot, was), now) in shots.iter().zip(&before).zip(&drawn) {
            if let Err(e) = alike(was, now) {
                let seen = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(shot.replace('/', "-"));
                std::fs::write(&seen, png(now).unwrap()).unwrap();
                panic!("{shot} is drawn in another way: {e}. It is now {}", seen.display());
            }
        }
        let mut again = Session::with_map(map, None).unwrap();
        assert_eq!(opened(&saved(&mut again).unwrap()).unwrap().map.semantic_hash().to_string(), was.map, "{file} is another map once saved again");
    }
}

/// The files of the recovery folder that `was` is known of.
fn folder_files(at: &std::path::Path, was: &recovery::Kept) -> recovery::Files {
    was.files.keys().map(|f| (f.clone(), std::fs::read(at.join(f)).unwrap_or_else(|e| panic!("{}/{f}: {e}", at.display())))).collect()
}

/// The same of the recovery folders: each file is what it was; the map that comes out is, in its content, its hash, its id floor and its
/// drawing; and so is the map with every stroke that waits restored, each of them making of it what it made.
fn check_folders(folder: &std::path::Path) {
    for (path, was) in golden::list::<recovery::Kept>(folder, recovery::LIST).unwrap() {
        let files = folder_files(&folder.join(&path), &was);
        let read = |f: &str| std::fs::read(folder.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
        let kept = recovery::beside(&path).into_iter().take(1 + usize::from(was.restored.is_some()));
        let kept: Vec<_> = kept.map(|[text, picture]| (String::from_utf8(read(&text)).unwrap().replace("\r\n", "\n"), read(&picture))).collect();
        let now = recovery::outcome(name_of(&path), &files).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(recovery::Kept::of(&files, &now, &kept), Some(was), "{path}");
        for (state, (reads, picture)) in now.maps().zip(&kept) {
            let as_json = |text: &str| serde_json::from_str::<Value>(text).unwrap()["document.json"].take();
            assert!(as_json(&state.reads) == as_json(reads), "{path} is another map than the text beside it");
            alike(picture, &state.picture).unwrap_or_else(|e| panic!("{path} is drawn in another way: {e}"));
        }
    }
}

/// Every golden map and recovery folder there is, is what it was. Of a final version there is each that this program makes; of a draft none.
#[test]
fn every_golden_map_opens_as_the_map_it_was_and_looks_as_it_did() {
    let (maps, folders) = (golden::list::<Golden>(&folder(), LIST).unwrap(), golden::list::<recovery::Kept>(&folder(), recovery::LIST).unwrap());
    let due = |names: Vec<String>, at: &dyn Fn(&str) -> String| names.iter().filter(|_| !bundle::DRAFT).map(|n| at(n)).collect::<Vec<_>>();
    let version = bundle::VERSION;
    let missing: Vec<String> = due(golden::sessions().unwrap().into_keys().collect(), &|n| golden::file(version, n))
        .into_iter()
        .filter(|f| !maps.contains_key(f))
        .chain(due(recovery::sessions().unwrap().into_keys().collect(), &|n| recovery::path(version, n)).into_iter().filter(|f| !folders.contains_key(f)))
        .collect();
    assert!(missing.is_empty(), "not written yet: cargo xtask freeze --write: {missing:?}");
    assert!(!bundle::DRAFT || maps.keys().chain(folders.keys()).all(|f| !f.starts_with(&format!("v{version}/"))), "written while the version is a draft");
    check_maps(&folder());
    check_folders(&folder());
}

/// The files as they are kept once the version is final, or in a draft as they are now.
fn files() -> Vec<(String, Vec<u8>)> {
    if bundle::DRAFT {
        return golden::sessions().unwrap().into_iter().map(|(name, c)| (name.clone(), written(&c).unwrap_or_else(|e| panic!("{name}: {e}")))).collect();
    }
    golden::list::<Golden>(&folder(), LIST).unwrap().into_keys().map(|f| (f.clone(), std::fs::read(folder().join(f)).unwrap())).collect()
}

/// The golden maps show everything the written schema of a map file has, so nothing is promised that no golden file holds: each field, there and
/// left out and, where that stands for something, said all the same; each name of a choice; each end of a number, a text and a list; each version of
/// a recipe and each brush. What is added to the format is added to a session in `testdata/golden-sessions/`. The ends no map reaches are
/// listed with why ([`reach::LEFT_OUT`]), and nothing is listed that a map reaches or the format has not.
#[test]
fn the_golden_maps_have_each_field_choice_usual_value_and_end() {
    let schema = schema::schema();
    let mut shown = Coverage::new(&schema).unwrap();
    files().iter().for_each(|(_, bytes)| shown.add(&both(bytes)));
    // Only a draft's files say that they are unstable, and none says that it is not; and what is listed in `uses` is what came after a first
    // release, or while the version was a draft in every file.
    let of_the_version = ["Meta.unstable", "Meta.uses", "Use."];
    let missing = shown.missing().into_iter().filter(|m| !of_the_version.iter().any(|w| m.starts_with(w)));
    let (left_out, missing): (Vec<String>, Vec<String>) = missing.partition(|m| reach::left_out(m));
    assert!(missing.is_empty(), "no golden map has these; add them to one: {missing:#?}");
    assert_eq!(left_out.len(), reach::LEFT_OUT.iter().map(|(_, ends)| ends.len()).sum::<usize>(), "left out are only {left_out:#?}");
    assert!(shown.all().len() > 1000, "{}", shown.all().len());
    for feature in fantasymapcraft_format::uses::FEATURES {
        assert!(
            files().iter().any(|(_, b)| both(b)["meta.json"]["uses"].as_array().is_some_and(|u| u.iter().any(|u| u["id"] == feature.id))),
            "{}",
            feature.id
        );
    }
}

/// The golden maps have a thing in every kind of place that a town has (docs/map-format.md, "City placement keys"), which the schema cannot tell.
#[test]
fn the_golden_maps_have_every_kind_of_place_in_a_town() {
    use fantasymapcraft_city::{BackKey, HouseKey, PartKey, TreeKey};
    use fantasymapcraft_doc::Payload;
    let mut seen = BTreeSet::new();
    for (name, bytes) in files() {
        let map = opened(&bytes).unwrap_or_else(|e| panic!("{name}: {e}")).map;
        for object in map.objects().iter() {
            let Payload::Instance { area: Some((of, slot)), .. } = object.payload() else { continue };
            let row = |whose: &str| HouseKey::from_slot(*slot).map(|k| format!("{whose} row, {:?} {:?}", k.way, k.side));
            seen.extend(match map.object(*of).map(|o| o.payload()) {
                Some(Payload::Line(_)) => row("a street's"),
                Some(Payload::Quarter(_)) => TreeKey::from_slot(*of, *slot)
                    .map(|_| "a tree".to_owned())
                    .or_else(|| BackKey::from_slot(*slot).map(|k| format!("a back building, {}", k.rank)))
                    .or_else(|| row("a quarter's")),
                Some(Payload::Wall(_)) => PartKey::from_slot(*slot).map(|k| {
                    let kind = match k {
                        PartKey::Gate { .. } => "a gate",
                        PartKey::Corner(_) => "a corner",
                        PartKey::Bank { .. } => "a bank",
                        PartKey::Between { .. } => "a tower between",
                    };
                    kind.to_owned()
                }),
                _ => None,
            });
        }
    }
    // Four rows each of streets and quarters, the two ranks, the trees, and what a wall has.
    assert_eq!(seen.len(), 4 + 4 + 2 + 1 + 4, "{seen:#?}");
}

/// The recovery folders hold every kind of patch and a stroke that waits on each thing one may be painted on. Once the version is final it is the
/// folders that were committed that are asked: what is added later needs a folder of its own, under a new name.
#[test]
fn the_golden_recovery_folders_have_every_kind_of_patch() {
    let folders: Vec<(String, recovery::Files)> = if bundle::DRAFT {
        recovery::sessions().unwrap().into_iter().map(|(name, c)| (name.clone(), recovery::written(&c).unwrap_or_else(|e| panic!("{name}: {e}")))).collect()
    } else {
        let listed = golden::list::<recovery::Kept>(&folder(), recovery::LIST).unwrap();
        listed.iter().map(|(path, was)| (path.clone(), folder_files(&folder().join(path), was))).collect()
    };
    let seen: BTreeSet<String> = folders.iter().flat_map(|(name, files)| recovery::holds(files).unwrap_or_else(|e| panic!("{name}: {e}"))).collect();
    let all = recovery::all();
    assert!(all.len() > 30, "{all:?}");
    assert_eq!(all.difference(&seen).collect::<Vec<_>>(), Vec::<&String>::new(), "no golden folder has these; add one that does");
}

/// What the recovery folders are made of: the same session leaves the same folder, whose map comes out, and each stroke left in it can be restored
/// and changes the map.
#[test]
fn the_folders_the_golden_ones_are_made_of_give_their_maps_and_strokes_back() {
    for (name, commands) in recovery::sessions().unwrap() {
        let files = recovery::written(&commands).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(files == recovery::written(&commands).unwrap(), "{name}: the same session leaves the same folder");
        let out = recovery::outcome(&name, &files).unwrap_or_else(|e| panic!("{name}: {e}"));
        let left = commands.iter().filter(|c| c.get("stroke").is_some()).count();
        assert_eq!(out.strokes.len(), left, "{name}: the strokes that wait");
        let hashes: Vec<&String> = std::iter::once(&out.map.map).chain(&out.strokes).collect();
        assert_eq!(hashes.iter().collect::<BTreeSet<_>>().len(), left + 1, "{name}: each stroke makes another map");
        let last = out.maps().last().unwrap();
        assert_eq!(&last.map, *hashes.last().unwrap(), "{name}");
        assert!(out.map.id_floor <= last.id_floor, "{name}: no id is given twice");
    }
}

/// Whether two texts of a map say the same; a number as a number, however it is written. With `usual`, one may say what is so without being
/// said and the other leave it out.
fn agree(a: &Value, b: &Value, usual: bool) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let there = |from: &serde_json::Map<String, Value>, to: &serde_json::Map<String, Value>| usual || from.keys().all(|k| to.contains_key(k));
            there(x, y) && there(y, x) && x.iter().all(|(k, v)| y.get(k).is_none_or(|w| agree(v, w, usual)))
        }
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(v, w)| agree(v, w, usual)),
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// What the golden files are made of reads back as itself: a world, a town and a dungeon with everything the reference
/// sessions put on them, each naming packs every host has, and their companions. What a map reads as is what its file says, held against
/// the file's own JSON: all of it, but that a companion with fields that were set says or leaves out what is usual as no writer of ours does.
#[test]
fn the_maps_the_golden_files_are_made_of_read_back_as_themselves() {
    for (name, commands) in golden::sessions().unwrap() {
        let bytes = written(&commands).unwrap_or_else(|e| panic!("{name}: {e}"));
        fits(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let map = opened(&bytes).unwrap_or_else(|e| panic!("{name}: {e}")).map;
        let read = serde_json::from_str::<Value>(&reads(&bytes).unwrap()).unwrap();
        let set = commands.iter().any(|c| c.get("set").is_some());
        assert!(agree(&read, &both(&bytes), set), "{name} reads as something else than its file says");
        assert_eq!(bytes, written(&commands).unwrap(), "{name}: the same session makes the same file");
        let again = saved(&mut Session::with_map(map.clone(), None).unwrap()).unwrap();
        assert_eq!(opened(&again).unwrap().map.semantic_hash(), map.semantic_hash(), "{name}");
        let shots = pictures(&name, map).unwrap_or_else(|e| panic!("{name}: {e}"));
        if let [whole, close] = shots.as_slice() {
            assert!(alike(&png(whole).unwrap(), close).is_err(), "{name}: another picture is told apart");
        }
    }
}

/// A map whose file says all that is usual looks as the one that leaves it out, and says nothing else.
#[test]
fn what_is_usual_changes_nothing_when_it_is_said() {
    let sessions = golden::sessions().unwrap();
    let said: Vec<_> = sessions.iter().filter(|(name, _)| name.ends_with("-said")).collect();
    assert!(said.len() > 2);
    for (name, commands) in said {
        let (last, before) = commands.split_last().unwrap();
        assert_eq!(last, &json!({ "set": "said" }));
        let (left_out, said) = (written(before).unwrap(), written(commands).unwrap());
        assert!(entries(&said).unwrap()[1].len() > entries(&left_out).unwrap()[1].len(), "{name} says more");
        assert!(agree(&both(&left_out), &both(&said), true), "{name}: nothing that was said is said otherwise");
        let [was, now] = [&left_out, &said].map(|bytes| pictures(name, opened(bytes).unwrap().map).unwrap());
        alike(&png(&was[0]).unwrap(), &now[0]).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

/// A map that a draft's program wrote before what nothing used was taken out of the file (docs/map-format.md §5.7) looks as that program
/// drew it: with a grain in its settings, and a sheet of paper that names an ink as its wear.
#[test]
fn a_drafts_map_with_what_is_gone_looks_as_it_did() {
    let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/draft");
    let bytes = std::fs::read(at.join("world-early.fmap")).unwrap();
    let document = &both(&bytes)["document.json"];
    assert!(document["settings"].get("tooth").is_some() && document["paper"].get("wear").is_some(), "it has them");
    let now = pictures("world-early", opened(&bytes).unwrap().map).unwrap();
    alike(&std::fs::read(at.join("world-early.png")).unwrap(), &now[0]).unwrap();
}

/// A recovery folder of a draft's program (at fbbe13d6) whose land had been settled with channels that are gone (docs/map-format.md §5.7). The
/// edits after its checkpoint, a stroke, its reshaping, a move, a settle and another stroke, each know the land by all that was in it: they are all replayed, the
/// map is the one that program made of them, without the channels, and what is done next is recovered too.
#[test]
fn a_drafts_journal_that_knew_channels_that_are_gone_is_replayed_whole() {
    let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/draft");
    let read = |name: &str| std::fs::read(at.join(name)).unwrap();
    let files: recovery::Files = ["HEAD", "cp-000000-1.fmc", "seg-000001.fmj"].map(|f| (f.to_owned(), read(&format!("recovery-channels/{f}")))).into();
    let of = |s: &Session| s.map().unwrap().semantic_hash();
    let made = read("recovery-channels.fmap");
    assert!(entries(&made).unwrap()[1].contains(r#""output":"load""#), "the program before kept them to the end");
    let (disk, dir) = recovery::planted(&files).unwrap();
    let (mut s, recovered) = recovery::recovered_in(&dir).unwrap();
    assert_eq!((recovered.restored, of(&s)), (5, opened(&made).unwrap().map.semantic_hash()));
    assert!(!s.map().unwrap().has_former());
    let step = json!({ "core": "world.land", "name": "Later" });
    let (caller, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
    fantasymapcraft_tools::registry().unwrap().invoke(&mut s, "layer.add", step, &caller, &cancel, &NoProgress).unwrap();
    let last = of(&s);
    drop(s);
    disk.reboot();
    assert_eq!(of(&recovery::recovered_in(&dir).unwrap().0), last);
}

/// The next version of the pack in `folder`: its colours others, its symbols twice as large.
fn next_version(folder: &str) -> Pack {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(folder);
    let mut files = Vec::new();
    let top = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().path());
    for path in top.flat_map(|p| if p.is_dir() { std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()).collect() } else { vec![p] }) {
        let name = path.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/");
        // The record of the files as they are, which these are not.
        if name == "ledger.toml" {
            continue;
        }
        let line = |l: &str| match l.split_once(" = ") {
            Some(("version", n)) if name == "pack.toml" => format!("version = {}", n.parse::<u32>().unwrap() + 1),
            Some(("default_size", n)) if name.starts_with("symbols/") => format!("default_size = {}", n.parse::<u32>().unwrap() * 2),
            Some((role, colour)) if name.starts_with("palettes/") && colour.starts_with("\"#") => format!("{role} = \"#{}\"", "c03070"),
            _ => l.to_owned(),
        };
        let text: Vec<String> = std::fs::read_to_string(&path).unwrap().lines().map(line).collect();
        files.push((name, text.join("\n") + "\n"));
    }
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, t)| (n.as_str(), t.as_bytes())).collect();
    Pack::load(&files, &PackLimits::default()).unwrap_or_else(|e| panic!("{folder}: {e:?}"))
}

/// A map keeps the version of each pack it was made with: the next version of every pack, installed beside it, changes
/// nothing in it. A new map takes the next.
#[test]
fn the_next_version_of_every_pack_changes_no_map_made_before() {
    let next: Vec<Pack> = [
        "packs/battle-stone-and-timber",
        "packs/city-market-town",
        "packs/world-marker",
        "packs/world-parchment",
        "packs/world-pencil",
        "crates/tools/packs/dev-world",
    ]
    .map(next_version)
    .into();
    let both: Vec<std::sync::Arc<Pack>> = next.iter().cloned().map(std::sync::Arc::new).chain(host_packs().unwrap()).collect();
    for (name, commands) in golden::sessions().unwrap().into_iter().filter(|(name, _)| ["battle", "city", "world"].contains(&name.as_str())) {
        let name = name.as_str();
        let map = made(&commands).unwrap().map().unwrap().clone();
        let was = pictures(name, map.clone()).unwrap();
        for (was, now) in was.iter().zip(&pictures_with(name, map.clone(), both.clone()).unwrap()) {
            alike(&png(was).unwrap(), now).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        let new = |packs: Vec<std::sync::Arc<Pack>>| {
            let mut s = Session::new().with_look(host_look(map.kind()).unwrap()).with_packs(packs);
            let (files, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
            fantasymapcraft_tools::registry().unwrap().invoke(&mut s, "map.new", json!({ "kind": map.kind() }), &files, &cancel, &NoProgress).unwrap();
            let refs = s.map().unwrap().packs().iter().map(|p| (p.id.as_str().to_owned(), p.version, p.content_hash));
            refs.collect::<Vec<_>>()
        };
        // It names the packs it named before they were there, each in its next version where there is one.
        let mut expected = new(host_packs().unwrap().into());
        for (id, version, hash) in &mut expected {
            if let Some(p) = next.iter().find(|p| p.manifest().id.as_str() == *id) {
                (*version, *hash) = (p.manifest().version, p.content_hash());
            }
        }
        assert_eq!(new(both.clone()), expected, "{name}: a new map takes the next");
        assert!(expected.iter().any(|(_, _, hash)| next.iter().any(|p| p.content_hash() == *hash)), "{name}");
    }
}

/// The D364 companions cover a built-in border and a package border, including strict file
/// admission and a missing package retaining the same reference on resave.
#[test]
fn title_border_companions_keep_their_references_and_refuse_an_unlisted_pack() {
    use fantasymapcraft_doc::{Decoration, Payload};
    let sessions = golden::sessions().unwrap();
    for name in ["world-title-built-in", "world-title-border", "world-title-lined"] {
        let bytes = written(&sessions[name]).unwrap();
        fits(&bytes).unwrap();
        let opened = opened(&bytes).unwrap();
        let title = opened
            .map
            .objects()
            .iter()
            .find_map(|o| match o.payload() {
                Payload::Decoration(Decoration::Title(t)) => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(title.drawn_as.is_some(), name != "world-title-built-in");
        let mut session = Session::with_map(opened.map.clone(), None).unwrap();
        let again = golden::opened(&saved(&mut session).unwrap()).unwrap();
        assert_eq!(again.map.semantic_hash(), opened.map.semantic_hash());
        if title.drawn_as.is_some() {
            let mut document = serde_json::to_value(&opened.map).unwrap();
            document["packs"].as_array_mut().unwrap().retain(|p| p["id"] != "community.test-pack");
            assert!(golden::with_document(&bytes, &document).is_err());
        }
        assert!(!pictures(name, opened.map).unwrap().is_empty());
    }
    let (one, _) = fantasymapcraft_testkit::test_pack::file(1).unwrap();
    assert_eq!(one, include_bytes!("../../testdata/golden-packs/test-pack-1.fmpack"));
}

/// The bytes, semantic hashes and PNGs came from the code before D364 (842d2a0d),
/// using the committed generator and original inputs; this reader cannot redefine its own baseline.
#[test]
fn pre_package_titles_keep_their_file_json_hash_and_pixels() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/legacy-titles");
    for look in ["parchment", "graphite"] {
        let read = |extension: &str| std::fs::read(root.join(format!("{look}.{extension}"))).unwrap();
        let bytes = read("fmap");
        let map = opened(&bytes).unwrap().map;
        assert_eq!(map.semantic_hash().to_string().as_bytes(), read("hash"));
        assert_eq!(serde_json::to_vec(&map).unwrap(), read("json"));
        // It names the packs of its day, and draws nothing of the one that has a later version now.
        let picture = pictures_now("legacy-titles", map.clone(), host_packs().unwrap().into()).unwrap();
        assert_eq!(png(&picture[0]).unwrap(), read("png"));
        let mut session = Session::with_map(map, None).unwrap();
        let split = |bytes: &[u8]| entries(bytes).unwrap();
        let ([was, document], [is, again]) = (split(&bytes), split(&saved(&mut session).unwrap()));
        assert!(document == again, "the map in the file, to the byte");
        // The program that wrote it, and that it was a draft and what drafts say they use, are of the day it is saved.
        let of_the_map = |meta: &str| {
            let mut meta: Value = serde_json::from_str(meta).unwrap();
            meta.as_object_mut().unwrap().retain(|field, _| !["app_version", "unstable", "uses"].contains(&field.as_str()));
            meta
        };
        assert_eq!(of_the_map(&was), of_the_map(&is));
    }
}

/// These four future references survive opening and saving; missing art changes no pixels.
#[test]
fn future_drawing_companion_retains_references_and_draws_the_fixed_kinds() {
    let sessions = golden::sessions().unwrap();
    let bytes = written(&sessions["battle-drawing-fallbacks"]).unwrap();
    fits(&bytes).unwrap();
    let opened = opened(&bytes).unwrap();
    assert_eq!(opened.map.drawing_refs().count(), 4);
    let mut session = Session::with_map(opened.map.clone(), None).unwrap();
    let again = golden::opened(&saved(&mut session).unwrap()).unwrap();
    assert_eq!(again.map.semantic_hash(), opened.map.semantic_hash());
    assert_eq!(serde_json::to_value(&again.map).unwrap(), serde_json::to_value(&opened.map).unwrap());
    let mut doc = serde_json::to_value(&opened.map).unwrap();
    doc["settings"].as_object_mut().unwrap().remove("ground_drawn_as");
    for object in doc["objects"].as_array_mut().unwrap() {
        let payload = &mut object["content"]["payload"];
        if let Some(surface) = payload.get_mut("surface") {
            surface.as_object_mut().unwrap().remove("drawn_as");
        }
        if let Some(plan) = payload.get_mut("wall_plan") {
            for field in ["walls", "rooms"] {
                for item in plan[field].as_array_mut().unwrap() {
                    item.as_object_mut().unwrap().remove("drawn_as");
                }
            }
        }
    }
    let plain = golden::opened(&golden::with_document(&bytes, &doc).unwrap()).unwrap();
    let before = pictures("battle-drawing-fallbacks", plain.map).unwrap();
    let after = pictures("battle-drawing-fallbacks", opened.map).unwrap();
    assert_eq!(before, after);
}
