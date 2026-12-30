//! A map with a pack that is not here (D328, docs/map-format.md §4.4): opened, seen, edited, exported and saved, it keeps all it
//! names, and is as it was made once the pack is there.
use fantasymapcraft_base::Explain;
use fantasymapcraft_derive::Notice;
use fantasymapcraft_doc::{Map, MapKind, MapLook, PackItemRef, PackRef, RefId};
use fantasymapcraft_pack::{Pack, PackLimits};
use fantasymapcraft_tools::packs::{host_look, host_packs};

use super::*;
use crate::label::test_fonts;
use crate::look::{drawn, saved, shown};

/// A pack somebody else made: a look, `frost`, and drawings for a kind of its own and for mountains.
fn annas() -> Pack {
    // Without its lines, which a pack made by others has as outlines.
    let mountain = include_str!("../../packs/dev-world/symbols/mountain-a.toml").split_once("\n[[parts]]\nrole = \"ink\"").unwrap().0;
    let cactus = mountain.replace("terrain.mountain", "terrain.cactus").replace("id = \"mountain-a\"", "id = \"cactus\"");
    let look = "id = \"frost\"\nname = \"Frost\"\nmode = \"world\"\npalette = \"development\"\n[styles.\"world.land\"]\nfill = \"#a0b0c0\"\n";
    let files = [
        ("looks/frost.toml", look),
        (
            "pack.toml",
            "format = 3\nid = \"anna.desert\"\nversion = 2\nname = \"Desert\"\nauthors = [\"Anna\"]\nlicence = \"CC0-1.0\"\nmade = \"code\"\nmodes = [\"world\"]\nsymbol_palettes = { world = \"development\" }\n",
        ),
        ("palettes/development.toml", include_str!("../../packs/dev-world/palettes/development.toml")),
        ("symbols/cactus.toml", &cactus),
        ("symbols/mountain-a.toml", mountain),
    ];
    Pack::load(&files.map(|(p, t)| (p, t.as_bytes())), &PackLimits::default()).unwrap()
}

pub(crate) fn on(map: Map, with: Option<Pack>) -> Session {
    Session::with_map(map, Some(host_look(MapKind::World).unwrap()))
        .unwrap()
        .with_packs(host_packs().unwrap().into_iter().chain(with.map(std::sync::Arc::new)))
        .with_fonts(test_fonts())
}

/// A map in Parchment, or in Anna's look, with her cactus by its slot, a mountain of hers by its drawing, one of the look's and a name.
pub(crate) fn made(hers: bool) -> Session {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]})).unwrap();
    let (map, pack) = (s.map().unwrap(), annas());
    let id = |s: &str| RefId::new(s).unwrap();
    let mut packs = map.packs().to_vec();
    packs.push(PackRef { id: id("anna.desert"), version: 2, content_hash: pack.content_hash(), name: None });
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    let mut look = map.look().clone();
    look.filled_from.push(id("anna.desert"));
    if hers {
        look = MapLook { filled_from: look.filled_from, ..MapLook::uniform(PackItemRef { pack: id("anna.desert"), id: id("frost") }) };
    }
    let mut s = on(map.with_look(look, packs).unwrap(), Some(pack));
    for (choice, x) in [
        (json!({"slot":"terrain.cactus","seed":1}), -80),
        (json!({"item":"mountain-a","pack":"anna.desert"}), 0),
        (json!({"slot":"terrain.mountain","seed":1}), 80),
    ] {
        let mut place = json!({"x":x,"y":0});
        place.as_object_mut().unwrap().extend(choice.as_object().unwrap().clone());
        call(&r, &mut s, "symbol.place", place).unwrap();
    }
    call(&r, &mut s, "label.add", json!({"text":"Harrow","style":"names.region","anchor":{"point":[0,60]}})).unwrap();
    s
}

/// What a map tells of packs and looks that are not here.
fn told(notices: &[String]) -> Vec<&String> {
    notices.iter().filter(|n| n.contains("anna.desert")).collect()
}

/// What a pack calls itself is written with it when a person's command names it, so whoever opens the map without it is told; the app's own
/// packs are not named so, and opening a map writes no name into it.
#[test]
fn a_map_tells_the_name_of_a_pack_that_is_not_here() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let name = |s: &Session, id: &str| s.map().unwrap().packs().iter().find(|p| p.id.as_str() == id).unwrap().name.clone();
    let mut s =
        Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap().into_iter().chain([std::sync::Arc::new(annas())]));
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "look.apply", json!({"pack":"anna.desert","look":"frost"})).unwrap();
    assert_eq!((name(&s, "anna.desert").as_deref(), name(&s, "world-parchment")), (Some("Desert"), None));
    let gone = Session::from_bundle(&saved(&mut s), Some(host_look(MapKind::World).unwrap()), &fantasymapcraft_format::BundleLimits::default()).unwrap();
    let gone = gone.with_packs(host_packs().unwrap()).with_fonts(test_fonts());
    let mut gone_with_a_name = gone;
    call(&r, &mut gone_with_a_name, "label.add", json!({"text":"Harrow","style":"names.region","anchor":{"point":[0,60]}})).unwrap();
    let words: Vec<String> = drawn(&gone_with_a_name).notices.iter().map(|n| n.message().english()).collect();
    assert!(told(&words).iter().any(|w| w.contains("“Desert”, anna.desert")), "{words:?}");

    // Made here without a name for it, as a program from before had it.
    let mut old = made(false);
    let bytes = saved(&mut old);
    let here = Session::from_bundle(&bytes, Some(host_look(MapKind::World).unwrap()), &fantasymapcraft_format::BundleLimits::default()).unwrap();
    let mut here = here.with_packs(host_packs().unwrap().into_iter().chain([std::sync::Arc::new(annas())])).with_fonts(test_fonts());
    call(&r, &mut here, "label.add", json!({"text":"Harrow","style":"names.region","anchor":{"point":[0,90]}})).unwrap();
    assert_eq!(name(&here, "anna.desert"), None);
}

#[test]
fn a_map_keeps_what_it_names_of_a_pack_that_is_not_here_through_edits_and_saving() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for hers in [false, true] {
        let mut whole = made(hers);
        let picture = shown(&drawn(&whole));
        let bytes = saved(&mut whole);
        let map = whole.map().unwrap().clone();

        let mut gone = Session::from_bundle(&bytes, Some(host_look(MapKind::World).unwrap()), &fantasymapcraft_format::BundleLimits::default())
            .unwrap()
            .with_packs(host_packs().unwrap())
            .with_fonts(test_fonts());
        let built = drawn(&gone);
        let of = built.notices.iter().filter_map(|n| match n {
            Notice::PackNotHere { pack, symbols, names, .. } => Some((pack.as_str(), *symbols, *names)),
            _ => None,
        });
        // In Parchment only what is hers; in her look the mountain by its kind too, and the name.
        assert_eq!(of.collect::<Vec<_>>(), [("anna.desert", if hers { 3 } else { 2 }, u64::from(hers))]);
        let look = built.notices.iter().filter(|n| matches!(n, Notice::OtherLook { drawn, .. } if drawn == "plain colours")).count();
        assert_eq!(look, usize::from(hers), "{:?}", built.notices);

        // The name is there, in letters of the program's own where hers are not.
        let letters = |b: &str| b.contains("Glyphs");
        assert!(letters(&picture) && letters(&shown(&built)));

        // A preview and an export say the same, in the same words.
        let words: Vec<String> = built.notices.iter().map(|n| n.message().english()).collect();
        assert_eq!(told(&words).len(), 1 + usize::from(hers), "{words:?}");
        let preview = call(&r, &mut gone, "render.preview", json!({"max_side":128})).unwrap();
        let preview: Vec<String> = preview.notices.iter().map(|n| n.english()).collect();
        assert_eq!(told(&preview), told(&words));
        let exports = crate::battle::Exports::new();
        let exported = exports.notices(&mut gone, "export.png", json!({"out":"map.png","width":128}));
        assert_eq!(told(&exported), told(&words));

        // Edited and saved without the pack, the map names all it named; with it, all is as it was.
        call(&r, &mut gone, "symbol.place", json!({"item":"castle.1","pack":"world-parchment","x":150,"y":0})).unwrap();
        call(&r, &mut gone, "history.undo", json!({})).unwrap();
        call(&r, &mut gone, "map.set_title", json!({"title":"Harrow"})).unwrap();
        let again = Session::from_bundle(&saved(&mut gone), None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
        let kept = again.map().unwrap();
        assert_eq!((kept.packs(), kept.look()), (map.packs(), map.look()));
        let objects = |map: &Map| map.objects().iter().map(|o| (o.id(), o.content().clone())).collect::<Vec<_>>();
        assert_eq!(objects(kept), objects(&map));
        let back = on(kept.clone(), Some(annas()));
        assert!(shown(&drawn(&back)) == picture);
        assert!(told(&drawn(&back).notices.iter().map(|n| n.message().english()).collect::<Vec<_>>()).is_empty());
    }
}

/// A look given from a pack without drawings is kept with the map as one without symbols of its own, so that a program without
/// that pack draws the map in plain colours with all its symbols, and says only that the look is not here.
#[test]
fn a_look_of_colours_only_given_and_missing_leaves_the_symbols() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let look = "id = \"dusk\"\nname = \"Dusk\"\nmode = \"world\"\n[styles.\"world.land\"]\nfill = \"#a0b0c0\"\n";
    let manifest =
        "format = 3\nid = \"anna.dusk\"\nversion = 1\nname = \"Dusk\"\nauthors = [\"Anna\"]\nmade = \"hand\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
    let files = [("looks/dusk.toml", look.as_bytes()), ("pack.toml", manifest.as_bytes())];
    let dusk = Pack::load(&files, &PackLimits::default()).unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap().into_iter().chain([std::sync::Arc::new(dusk)]));
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    assert!(s.map().unwrap().look().symbols.is_some() && s.map().unwrap().look().text.is_some(), "Parchment has both");
    call(&r, &mut s, "symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0,"seed":1})).unwrap();
    let art = |s: &Session| drawn(s).list.defs().symbols().iter().map(|d| matches!(d, fantasymapcraft_derive::SymbolDef::Art(_))).collect::<Vec<_>>();
    call(&r, &mut s, "look.apply", json!({"pack":"anna.dusk","look":"dusk"})).unwrap();
    let given = s.map().unwrap().look().clone();
    assert!(given.symbols.is_none() && given.text.is_none() && given.uniform_look().is_some());
    assert_eq!(art(&s), [true]);

    let mut gone = Session::from_bundle(&saved(&mut s), Some(host_look(MapKind::World).unwrap()), &fantasymapcraft_format::BundleLimits::default())
        .unwrap()
        .with_packs(host_packs().unwrap());
    assert_eq!(gone.map().unwrap().look(), &given);
    assert_eq!(art(&gone), [true]);
    let words: Vec<String> = drawn(&gone).notices.iter().map(|n| n.message().english()).collect();
    assert!(words.len() == 1 && words[0].contains("anna.dusk/dusk"), "{words:?}");
    call(&r, &mut gone, "symbol.place", json!({"slot":"terrain.hill","x":60,"y":0,"seed":1})).unwrap();
    assert_eq!(art(&gone), [true, true], "and more can be placed");
}
