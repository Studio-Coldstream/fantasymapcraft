//! A pack made by others through the whole way (D357): taken from on maps of every kind, saved, opened by a program without it and by one with it
//! again; another version in its place, with a person's yes and without; taken away while a map uses it; another pack that calls itself the same;
//! and a map that a crash left. The pack is `community.test-pack`, made by [`fantasymapcraft_testkit::test_pack`].

use std::sync::Arc;

use fantasymapcraft_base::Explain;
use fantasymapcraft_engine::NotOffered;
use fantasymapcraft_format::{BundleLimits, fmpack};
use fantasymapcraft_pack::{Pack, PackLimits};
use fantasymapcraft_testkit::memfs::MemFs;
use fantasymapcraft_testkit::test_pack::{self, ADDED, ID, LOOK, NAME, PAPER, REDRAWN};
use fantasymapcraft_tools::packs::{host_look, host_packs};

use super::*;
use crate::packs_live::{drawn, saved};
use crate::scatter::rect;

fn r() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

fn run(s: &mut Session, tool: &str, params: Value) -> Outcome {
    call(&r(), s, tool, params.clone()).unwrap_or_else(|e| panic!("{tool} {params}: {}", e.message().english()))
}

/// The test pack, version `version`, read from its file as a person's program reads it; `stands_in` is the person's yes.
fn pack(version: u32, stands_in: bool) -> Arc<Pack> {
    let (file, _) = test_pack::file(version).unwrap();
    Arc::new(fmpack::read(&file, &PackLimits::default(), &mut || true).unwrap().standing_in(stands_in))
}

fn packs(theirs: &[Arc<Pack>]) -> Vec<Arc<Pack>> {
    host_packs().unwrap().into_iter().chain(theirs.iter().cloned()).collect()
}

fn opened(bytes: &[u8], theirs: &[Arc<Pack>]) -> Session {
    let s = Session::from_bundle(bytes, None, &BundleLimits::default()).unwrap();
    let look = host_look(s.map().unwrap().kind()).unwrap();
    s.with_look(look).with_packs(packs(theirs)).with_fonts(crate::label::test_fonts())
}

/// A new map of `kind` with things of the test pack on it, by every way there is: a kind only it has, one our packs have too, one drawing of
/// it, and on a World map an area full of it, its paper and its look.
fn made(kind: &str) -> Session {
    let mut s = Session::new().with_packs(packs(&[pack(1, false)])).with_fonts(crate::label::test_fonts());
    run(&mut s, "map.new", json!({"kind":kind,"seed":5}));
    let look = host_look(s.map().unwrap().kind()).unwrap();
    let mut s = s.with_look(look);
    let (own, shared, item) = match kind {
        "world" => ("terrain.dune", "terrain.hill", "terrain.dune.2"),
        "city" => ("town.kiosk", "town.kiosk", "town.kiosk.1"),
        _ => ("prop.crystal", "prop.barrel", "prop.crystal.1"),
    };
    if kind == "world" {
        run(&mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]}));
    }
    run(&mut s, "symbol.place", json!({"slot":own,"pack":ID,"x":-8,"y":0,"seed":1}));
    run(&mut s, "symbol.place", json!({"slot":shared,"pack":ID,"x":0,"y":0,"seed":2}));
    run(&mut s, "symbol.place", json!({"item":item,"pack":ID,"x":8,"y":0}));
    if kind == "world" {
        run(&mut s, "scatter.fill", json!({"polygon":[rect(100.0, 100.0, 200.0, 200.0)],"mix":[{"slot":"terrain.dune","pack":ID}],"spacing":10,"seed":3}));
        run(&mut s, "paper.set", json!({"pack":ID,"preset":PAPER,"seed":4}));
        run(&mut s, "look.apply", json!({"pack":ID,"look":LOOK}));
    }
    s
}

/// What drawing `s` says of the test pack.
fn told(s: &Session) -> Vec<String> {
    let built = crate::look::drawn(s);
    built.notices.iter().map(|n| n.message().english()).filter(|n| n.contains(ID)).collect()
}

/// Saved with the pack, opened without it, saved there and opened with it again, a map is the one it was: every kind, to the byte of its file and of
/// its picture. Without the pack what it gave is boxes, said once with the name it has.
#[test]
fn a_map_with_a_pack_from_outside_goes_through_a_program_without_it() {
    for kind in ["world", "city", "battle"] {
        let mut s = made(kind);
        let (picture, file) = (drawn(&mut s), saved(&mut s));
        assert!(told(&s).is_empty(), "{:?}", told(&s));
        assert!(drawn(&mut opened(&file, &[pack(1, false)])) == picture, "{kind}: opened where the pack is");

        let mut without = opened(&file, &[]);
        assert!(drawn(&mut without) != picture);
        let words = told(&without);
        assert!(words.iter().filter(|w| w.contains("marked placeholders")).count() == 1, "{kind}: {words:?}");
        assert!(words.iter().all(|w| w.contains(&format!("“{NAME}”, {ID}"))), "{kind}: {words:?}");
        let again = saved(&mut without);
        assert!(again == file, "{kind}: opening and saving writes nothing anew");
        assert!(drawn(&mut opened(&again, &[pack(1, false)])) == picture, "{kind}: once the pack is there");

        // An edit there, of something else, leaves what it names whole.
        run(&mut without, "map.set_title", json!({"title":"Harrow"}));
        run(&mut without, "history.undo", json!({}));
        assert!(drawn(&mut opened(&saved(&mut without), &[pack(1, false)])) == picture, "{kind}: after an edit and its undo");
    }
}

/// Which way a thing is taken: by its kind, and the pack joins what the map is filled from, where nothing else draws it; by its drawing where our packs draw
/// the kind already, so nothing that is there changes. Each is one step back.
#[test]
fn a_map_takes_a_new_kind_by_its_slot_and_a_known_one_by_its_drawing() {
    use fantasymapcraft_doc::{Payload, SymbolChoice};
    let mut s = Session::new().with_packs(packs(&[pack(1, false)]));
    run(&mut s, "map.new", json!({"kind":"world"}));
    let choice = |s: &Session, out: &Outcome| match s
        .map()
        .unwrap()
        .object(fantasymapcraft_base::ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap())
        .unwrap()
        .payload()
    {
        Payload::Instance { choice, .. } => choice.clone(),
        p => panic!("{p:?}"),
    };
    let filled = |s: &Session| s.map().unwrap().look().filled_from.iter().any(|f| f.as_str() == ID);
    let name = |s: &Session| s.map().unwrap().packs().iter().find(|p| p.id.as_str() == ID).map(|p| p.name.clone());
    let before = s.map().unwrap().semantic_hash();

    let hill = run(&mut s, "symbol.place", json!({"slot":"terrain.hill","pack":ID,"x":0,"y":0,"seed":1}));
    assert!(matches!(choice(&s, &hill), SymbolChoice::Pinned { pack, .. } if pack.id.as_str() == ID && pack.name.is_none()));
    assert!(!filled(&s) && name(&s) == Some(Some(NAME.to_owned())), "listed for its name, and it fills nothing");
    run(&mut s, "history.undo", json!({}));
    assert_eq!(s.map().unwrap().semantic_hash(), before);

    let dune = run(&mut s, "symbol.place", json!({"slot":"terrain.dune","pack":ID,"x":0,"y":0,"seed":1,"more":[{"x":9,"y":0}]}));
    assert!(matches!(choice(&s, &dune), SymbolChoice::Slot { slot, .. } if slot.as_str() == "terrain.dune") && filled(&s));
    assert!(call(&r(), &mut s, "symbol.place", json!({"slot":"terrain.dune","x":0,"y":0})).is_ok(), "the map has the kind now");
    let ours = run(&mut s, "symbol.place", json!({"slot":"terrain.hill","x":0,"y":0,"seed":1}));
    assert!(matches!(choice(&s, &ours), SymbolChoice::Slot { .. }));
    run(&mut s, "history.undo", json!({}));
    run(&mut s, "history.undo", json!({}));
    run(&mut s, "history.undo", json!({}));
    assert_eq!(s.map().unwrap().semantic_hash(), before);

    // Without its name it is not taken, for nobody asked for it.
    assert!(call(&r(), &mut s, "symbol.place", json!({"slot":"terrain.dune","x":0,"y":0})).is_err());
    assert!(call(&r(), &mut s, "symbol.place", json!({"item":"terrain.dune.1","x":0,"y":0})).is_err());
    assert!(call(&r(), &mut s, "symbol.place", json!({"slot":"terrain.lake","pack":ID,"x":0,"y":0})).is_err());
}

/// Version 2 in place of 1: with the person's yes the map is drawn from it, the drawings that are the same as they were and the one drawn anew in its
/// place, and that is said; without it nothing of it is used. The map names version 1 all the while.
#[test]
fn another_version_stands_in_only_with_the_persons_yes() {
    let mut s = made("world");
    let (picture, file) = (drawn(&mut s), saved(&mut s));
    let boxes = drawn(&mut opened(&file, &[]));
    let mut no = opened(&file, &[pack(2, false)]);
    assert!(drawn(&mut no) == boxes, "as without any");
    assert!(told(&no).iter().any(|w| w.contains("is not here")), "{:?}", told(&no));

    let mut yes = opened(&file, &[pack(2, true)]);
    let stood = drawn(&mut yes);
    assert!(stood != boxes && stood != picture, "all is drawn, and one drawing is another");
    let words: Vec<String> = crate::look::drawn(&yes).notices.iter().map(|n| n.message().english()).collect();
    assert!(words.iter().any(|w| w.contains("version 2") && w.contains("version 1")), "{words:?}");
    assert!(!words.iter().any(|w| w.contains("is not here")), "{words:?}");
    assert!(saved(&mut yes) == file, "the map names what it did");
    // Where both are here the very one is taken.
    assert!(drawn(&mut opened(&file, &[pack(2, true), pack(1, false)])) == picture);
    // What a person takes now is of the version that is here.
    run(&mut yes, "symbol.place", json!({"item":ADDED,"pack":ID,"x":30,"y":0}));
    assert!(call(&r(), &mut opened(&file, &[pack(1, false)]), "symbol.place", json!({"item":ADDED,"pack":ID,"x":30,"y":0})).is_err());
    assert!(pack(2, false).replaces_in(&pack(1, false).key(), &fantasymapcraft_pack::ItemId::new(REDRAWN).unwrap()));
}

/// The pack goes while its map is open, and comes back: undo and redo go over it, and the map stays what it is.
#[test]
fn a_pack_taken_away_while_its_map_is_open_leaves_the_map_whole() {
    let mut s = made("world");
    let (picture, file, hash) = (drawn(&mut s), saved(&mut s), s.map().unwrap().semantic_hash());
    s.set_packs(packs(&[])).unwrap();
    assert!(drawn(&mut s) != picture && saved(&mut s) == file);
    for _ in 0..4 {
        run(&mut s, "history.undo", json!({}));
    }
    for _ in 0..4 {
        run(&mut s, "history.redo", json!({}));
    }
    assert!(call(&r(), &mut s, "symbol.place", json!({"slot":"terrain.dune","pack":ID,"x":0,"y":0})).is_err());
    s.set_packs(packs(&[pack(1, false)])).unwrap();
    assert_eq!(s.map().unwrap().semantic_hash(), hash);
    assert!(drawn(&mut s) == picture);
    // A word on the pack changes what is drawn, so it is another set.
    let mut two = opened(&file, &[pack(2, false)]);
    let boxes = drawn(&mut two);
    two.set_packs(packs(&[pack(2, true)])).unwrap();
    assert!(drawn(&mut two) != boxes);
}

/// Another pack that calls itself the same, version and all, gives the map nothing, and that is said.
#[test]
fn another_pack_of_the_same_name_and_version_is_not_taken_for_it() {
    let mut s = made("city");
    let (picture, file) = (drawn(&mut s), saved(&mut s));
    let manifest = format!(
        "format = 3\nid = \"{ID}\"\nversion = 1\nname = \"{NAME}\"\nauthors = [\"Bo\"]\nlicence = \"CC0-1.0\"\nmade = \"hand\"\nmodes = [\"city\"]\nsymbol_palettes = {{ city = \"p\" }}\n"
    );
    let palette = "id = \"p\"\nname = \"P\"\nmode = \"city\"\nroles = { landmark = \"#ff0000\" }\nprint = { landmark = { grey = 99 } }\n";
    let kiosk = "id = \"town.kiosk.1\"\nmode = \"city\"\nslot = \"town.kiosk\"\nweight = 1\nview = \"top_down\"\nsize = [1024, 1024]\nanchor = [512, 512]\ndefault_size = 1024\n\
                 footprint = { outer = [[0, 0], [0, 1024], [1024, 1024], [1024, 0]] }\n[[parts]]\nrole = \"landmark\"\nkind = \"fill\"\nfill = [{ outer = [[0, 0], [0, 1024], [1024, 1024], [1024, 0]] }]\n";
    let files = [("pack.toml", manifest.as_str()), ("palettes/p.toml", palette), ("symbols/town.kiosk.1.toml", kiosk)];
    let other = Arc::new(Pack::load(&files.map(|(p, t)| (p, t.as_bytes())), &PackLimits::default()).unwrap().standing_in(true));
    let mut with_it = opened(&file, std::slice::from_ref(&other));
    assert!(drawn(&mut with_it) == drawn(&mut opened(&file, &[])));
    assert!(told(&with_it).iter().any(|w| w.contains("another package that calls itself the same")), "{:?}", told(&with_it));
    assert!(drawn(&mut opened(&file, &[other, pack(1, false)])) == picture);
}

/// A map with the pack that a crash left comes back whole, whether the pack is there then or not.
#[test]
fn a_map_with_the_pack_comes_back_after_a_crash() {
    let fs = MemFs::new();
    let mut s = made("battle");
    s.attach(crate::durability::owned(&fs), crate::durability::options()).unwrap();
    run(&mut s, "symbol.place", json!({"slot":"prop.crystal","pack":ID,"x":2,"y":2,"seed":9}));
    let (picture, hash) = (drawn(&mut s), s.map().unwrap().semantic_hash());
    drop(s);
    fs.reboot();
    let (back, _) = Session::recover(crate::durability::owned(&fs), None, crate::durability::options()).unwrap();
    assert_eq!(back.map().unwrap().semantic_hash(), hash);
    assert_eq!(back.map().unwrap().packs().iter().find(|p| p.id.as_str() == ID).unwrap().name.as_deref(), Some(NAME));
    let look = host_look(back.map().unwrap().kind()).unwrap();
    let mut back = back.with_look(look).with_packs(packs(&[])).with_fonts(crate::label::test_fonts());
    assert!(drawn(&mut back) != picture);
    back.set_packs(packs(&[pack(1, false)])).unwrap();
    assert!(drawn(&mut back) == picture);
}

/// What a person does not show is not offered, and drawn as ever.
#[test]
fn a_pack_that_is_not_shown_is_not_offered_and_draws_as_ever() {
    let mut s = made("city");
    let kinds = |s: &mut Session| run(s, "symbol.list", json!({"picture":false})).value["slots"].to_string();
    let named = |s: &mut Session| run(s, "symbol.list", json!({"picture":false})).value["packs"].to_string();
    assert!(kinds(&mut s).contains("\"Kiosk\"") && named(&mut s).contains(ID), "by the name the pack gives it: {}", kinds(&mut s));
    let picture = drawn(&mut s);
    s.set_not_offered(NotOffered { theirs: [pack(1, false).key()].into(), ..NotOffered::default() });
    assert!(!kinds(&mut s).contains("town.kiosk") && !named(&mut s).contains(ID));
    assert!(drawn(&mut s) == picture);
    let mut world = made("world");
    let lists = |s: &mut Session| {
        (run(s, "paper.list", json!({})).value["papers"].to_string().contains(ID), run(s, "look.list", json!({})).value["looks"].to_string().contains(ID))
    };
    assert_eq!(lists(&mut world), (true, true));
    run(&mut world, "look.apply", json!({"pack":"world-pencil","look":"graphite"}));
    world.set_not_offered(NotOffered { theirs: [pack(1, false).key()].into(), ..NotOffered::default() });
    assert_eq!(lists(&mut world), (false, false));
}

/// A look may say which of our packs gives what its own has not: on a map with nothing on it yet that one is asked first; one that has things keeps its order.
#[test]
fn a_look_from_outside_names_the_pack_that_fills_a_new_map() {
    let started = |things: bool| {
        let mut s = Session::new().with_packs(packs(&[pack(1, false)]));
        run(&mut s, "map.new", json!({"kind":"world"}));
        if things {
            run(&mut s, "symbol.place", json!({"slot":"terrain.hill","x":0,"y":0}));
        }
        let map = s.map().unwrap();
        let mut look = map.look().clone();
        look.filled_from.reverse();
        let mut s = Session::with_map(map.with_look(look, map.packs().to_vec()).unwrap(), None).unwrap().with_packs(packs(&[pack(1, false)]));
        run(&mut s, "look.apply", json!({"pack":ID,"look":LOOK}));
        s.map().unwrap().look().filled_from.iter().map(|f| f.as_str().to_owned()).collect::<Vec<_>>()
    };
    let (new, old) = (started(false), started(true));
    assert_eq!(new[0], "world-parchment");
    assert!(old[0] != "world-parchment" && old.len() == new.len());
}

/// Two versions are here and only one is shown: what is offered and what is taken by the pack's name is that one's, though the other is newer; and with both
/// shown the newest. A map that names one goes on with that one.
#[test]
fn what_is_taken_by_name_is_of_the_newest_version_that_is_shown() {
    use fantasymapcraft_base::io::OwnedDir;
    use fantasymapcraft_tools::shelf::PackShelf;
    let fs = MemFs::new();
    let mut shelf = PackShelf::new(OwnedDir::new(Box::new(fs.dir("packs"))));
    let ours = host_packs().unwrap().to_vec();
    for version in [1, 2] {
        shelf.add(&test_pack::file(version).unwrap().0, false, &ours, &mut || true).unwrap();
    }
    let mut started = |shown: [bool; 2]| {
        for (version, shown) in [1, 2].into_iter().zip(shown) {
            shelf.set(&pack(version, false).key(), Some(shown), None).unwrap();
        }
        let listed = shelf.list(&mut || true).unwrap();
        let mut s = Session::new().with_packs(listed.loaded(ours.iter().cloned())).with_look(host_look(fantasymapcraft_doc::MapKind::World).unwrap());
        s.set_not_offered(listed.not_shown());
        run(&mut s, "map.new", json!({"kind":"world"}));
        s
    };
    let has_added = |s: &mut Session| run(s, "symbol.list", json!({"pack":ID,"picture":false})).value.to_string().contains(ADDED);
    let version = |s: &mut Session| s.map().unwrap().packs().iter().find(|p| p.id.as_str() == ID).unwrap().version;
    let mut old = started([true, false]);
    assert!(!has_added(&mut old));
    let looks = run(&mut old, "look.list", json!({})).value["looks"].clone();
    assert!(looks.as_array().unwrap().iter().any(|l| l["pack"] == ID && l["version"] == 1), "{looks}");
    assert!(run(&mut old, "paper.list", json!({})).value.to_string().contains(ID));
    run(&mut old, "symbol.place", json!({"slot":"terrain.dune","pack":ID,"x":0,"y":0}));
    assert_eq!(version(&mut old), 1);
    run(&mut old, "look.apply", json!({"pack":ID,"look":LOOK}));
    assert_eq!(version(&mut old), 1);

    let mut both = started([true, true]);
    assert!(has_added(&mut both));
    run(&mut both, "look.apply", json!({"pack":ID,"look":LOOK}));
    assert_eq!(version(&mut both), 2);
    // Neither shown: nothing is offered, and a command that names it takes the newest.
    let mut none = started([false, false]);
    assert!(!run(&mut none, "look.list", json!({})).value.to_string().contains(ID));
    run(&mut none, "symbol.place", json!({"slot":"terrain.dune","pack":ID,"x":0,"y":0}));
    assert_eq!(version(&mut none), 2);
}
