//! A kind of symbol a pack keeps for the maps that have it (`kept_slots`, D346): those stay as they were, and what is new is of the kind
//! taken instead.
use super::*;

use fantasymapcraft_base::Explain as _;

use fantasymapcraft_doc::{Bookkeeping, LoadedMap, Map, MapKind, Payload, SymbolChoice};
use fantasymapcraft_tools::packs::{host_look, host_packs};
use fantasymapcraft_tools::symbol::slot_of_choice;

use crate::scatter::rect;

const KEPT: &str = "terrain.mountain.low.hatched";
const NOW: &str = "terrain.mountain.low.hatched.short";

/// `map` as it was made when [`NOW`] had not been drawn: its symbols of that kind are of the kept one.
fn as_made_before(map: &Map) -> Map {
    let text = serde_json::to_string(map).unwrap().replace(NOW, KEPT);
    serde_json::from_str::<LoadedMap>(&text).unwrap().into_map(&mut Bookkeeping::default()).unwrap()
}

fn session(map: Option<Map>) -> Session {
    let s = map.map_or_else(Session::new, |map| Session::with_map(map, None).unwrap());
    s.with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap())
}

/// The slot of each symbol there is and where it stands, one by one.
fn standing(s: &Session) -> Vec<(u64, String, i64, i64)> {
    let shown = s.map().unwrap().objects().iter().filter_map(|o| match o.payload() {
        Payload::Instance { choice, xform, placement, .. } if !placement.tombstone => {
            Some((o.id().raw(), slot_of_choice(s.packs(), choice).unwrap().to_string(), xform.x, xform.y))
        }
        _ => None,
    });
    shown.collect()
}

/// A map made before has a mountain of the kept kind and a fill of them. Edited nearby they are what they were, and so are their copies and
/// the fill arranged again. Nothing new is of that kind there either, and another picture for one of them is one of those offered now.
#[test]
fn a_map_keeps_a_kind_the_packs_no_longer_offer() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for (pack, look) in [("world-parchment", "parchment"), ("world-pencil", "graphite")] {
        let mut s = session(None);
        let fill = json!({"polygon":[rect(-200.0, 100.0, 200.0, 300.0)],"mix":[{"slot":NOW}],"seed":4});
        for (tool, p) in [
            ("map.new", json!({"kind":"world"})),
            ("look.apply", json!({"pack":pack,"look":look})),
            ("land.fill_polygon", json!({"rings":[rect(-500.0, -500.0, 500.0, 500.0)]})),
            ("symbol.place", json!({"slot":NOW,"x":0,"y":0,"seed":2})),
            ("scatter.fill", fill.clone()),
        ] {
            call(&r, &mut s, tool, p).unwrap();
        }
        let mut s = session(Some(as_made_before(s.map().unwrap())));
        let before = standing(&s);
        assert!(before.len() > 10 && before.iter().all(|(_, slot, ..)| slot == KEPT), "{pack}: {before:?}");
        let alone = before.iter().find(|(.., x, y)| (*x, *y) == (0, 0)).unwrap().0;

        // Beside them, far enough not to be in their way: they are those they were, where they were.
        call(&r, &mut s, "symbol.place", json!({"slot":NOW,"x":0,"y":-300,"seed":1})).unwrap();
        let after = standing(&s);
        assert!(before.iter().all(|one| after.contains(one)) && after.len() == before.len() + 1, "{pack}: {after:?}");
        // A road through the fill, which gives way with what it has.
        call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[-300, 200], [300, 200]]})).unwrap();
        let moved = standing(&s);
        let new = |of: &[(u64, String, i64, i64)]| of.iter().filter(|(_, slot, ..)| slot == NOW).count();
        assert!(moved.len() < after.len() && new(&moved) == 1, "{pack}: {moved:?}");

        // Arranged again, and its own mix given back with another weight, the fill keeps to its kind; its copies are of it too.
        let of = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap().id().raw();
        for p in [json!({"fill":of,"seed":9}), json!({"fill":of,"mix":[{"slot":KEPT,"weight":3},{"slot":"terrain.hill"}]})] {
            call(&r, &mut s, "scatter.update", p).unwrap();
            let kept = standing(&s).iter().filter(|(id, slot, ..)| slot == KEPT && *id != alone).count();
            assert!(kept > 1 && new(&standing(&s)) == 1, "{pack}: {kept} of {:?}", standing(&s));
        }
        let had = standing(&s).len();
        call(&r, &mut s, "object.duplicate", json!({"ids":[alone],"offset":[-350,-350]})).unwrap();
        let all = standing(&s);
        assert!(all.len() == had + 1 && new(&all) == 1, "{pack}: {all:?}");
        // Whatever the map has, nothing new is of that kind.
        let mut again = fill;
        again["mix"][0]["slot"] = json!(KEPT);
        let stroke = json!([{"t_ms":0,"x":-400,"y":-400},{"t_ms":50,"x":400,"y":-400}]);
        for (tool, p) in [
            ("symbol.place", json!({"slot":KEPT,"x":-300,"y":-300})),
            ("symbol.place", json!({"item":"low-mountain-hatched.2","pack":pack,"x":-300,"y":-300})),
            ("symbol.swap", json!({"ids":[alone],"item":"low-mountain-hatched.3","pack":pack})),
            ("scatter.fill", again),
            ("scatter.spray", json!({"samples":stroke,"device":"synthetic","half_width":40,"mix":[{"slot":KEPT}],"seed":1})),
            ("symbol.list", json!({"slot":KEPT,"picture":false})),
        ] {
            let why = call(&r, &mut s, tool, p.clone()).unwrap_err().error.message().english();
            assert!(why.contains(NOW), "{tool} {p}: {why}");
        }
        assert_eq!(standing(&s), all, "{pack}: refused, nothing is placed");
        for asked in [json!({"picture":false}), json!({"pack":pack,"picture":false})] {
            let listed = call(&r, &mut s, "symbol.list", asked).unwrap().value;
            let slots: Vec<&str> = listed["slots"].as_array().unwrap().iter().map(|e| e["slot"].as_str().unwrap()).collect();
            assert!(slots.contains(&NOW) && !slots.contains(&KEPT), "{pack}: {slots:?}");
        }
        call(&r, &mut s, "symbol.swap", json!({"ids":[alone],"seed":5})).unwrap();
        assert!(standing(&s).iter().any(|(id, slot, ..)| *id == alone && slot == NOW), "{pack}: another picture is one of those there are now");
    }
}

/// On a map without it, whoever names the kept kind or one of its drawings is told which to take.
#[test]
fn a_kept_kind_is_not_given_to_a_map_without_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session(None);
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[rect(-500.0, -500.0, 500.0, 500.0)]})).unwrap();
    let area = json!([rect(-200.0, 100.0, 200.0, 300.0)]);
    let drawing = json!({"item":"low-mountain-hatched.2","pack":"world-parchment"});
    for (tool, p) in [
        ("symbol.place", json!({"slot":KEPT,"x":0,"y":0})),
        ("symbol.place", json!({"item":"low-mountain-hatched.2","pack":"world-parchment","x":0,"y":0})),
        ("scatter.fill", json!({"polygon":area,"mix":[{"slot":KEPT}]})),
        ("scatter.fill", json!({"polygon":area,"mix":[drawing]})),
        ("symbol.list", json!({"slot":KEPT,"picture":false})),
        ("symbol.list", json!({"slot":KEPT,"pack":"world-pencil","picture":false})),
    ] {
        let why = call(&r, &mut s, tool, p.clone()).unwrap_err().error.message().english();
        assert!(why.contains(NOW), "{tool} {p}: {why}");
    }
    let none = s.map().unwrap().objects().iter().any(|o| matches!(o.payload(), Payload::Instance { choice: SymbolChoice::Slot { .. }, .. }));
    assert!(!none, "nothing was placed");
}

/// The pack `id` with a hill `hill-a` in `terrain.hill`, which it keeps only for maps that have it, and `soft-a` in `instead` to take for it.
fn retiring(id: &str, instead: &str) -> fantasymapcraft_pack::Pack {
    let hill = include_str!("../../packs/dev-world/symbols/hill-a.toml");
    let soft = hill.replace("id = \"hill-a\"", "id = \"soft-a\"").replace("slot = \"terrain.hill\"", &format!("slot = \"{instead}\""));
    let manifest = format!(
        "format = 1\nid = \"{id}\"\nversion = 1\nname = \"{id}\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\narea_slots = [\"{instead}\"]\n[kept_slots]\n\"terrain.hill\" = \"{instead}\"\n"
    );
    let files: [(&str, &[u8]); 4] = [
        ("pack.toml", manifest.as_bytes()),
        ("palettes/development.toml", include_bytes!("../../packs/dev-world/palettes/development.toml")),
        ("symbols/hill-a.toml", hill.as_bytes()),
        ("symbols/soft-a.toml", soft.as_bytes()),
    ];
    fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

/// Which kind is no longer offered is the word of the pack that draws it: another one loaded beside it, which keeps a kind of that name
/// for its own maps, changes nothing.
#[test]
fn a_pack_retires_only_what_it_draws_itself() {
    const HILL: &str = "terrain.hill";
    let r = fantasymapcraft_tools::registry().unwrap();
    let elsewhere = retiring("elsewhere", "terrain.hill.round");
    // Loaded first and last: the order says nothing.
    for first in [true, false] {
        let ours = host_packs().unwrap().to_vec();
        let ours = ours.iter().map(|p| p.as_ref().clone());
        let packs: Vec<_> = if first { std::iter::once(elsewhere.clone()).chain(ours).collect() } else { ours.chain([elsewhere.clone()]).collect() };
        let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(packs);
        call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
        call(&r, &mut s, "land.fill_polygon", json!({"rings":[rect(-500.0, -500.0, 500.0, 500.0)]})).unwrap();
        let placed = call(&r, &mut s, "symbol.place", json!({"slot":HILL,"x":0,"y":0,"seed":2})).unwrap().value["ids"]["object"].as_u64();
        let hill = placed.unwrap_or_else(|| standing(&s)[0].0);
        call(&r, &mut s, "symbol.swap", json!({"ids":[hill],"seed":5})).unwrap();
        assert_eq!(standing(&s)[0].1, HILL, "another picture of the same kind");
        let listed = call(&r, &mut s, "symbol.list", json!({"picture":false})).unwrap().value;
        assert!(listed["slots"].as_array().unwrap().iter().any(|e| e["slot"] == HILL), "{listed}");
        // Its own drawing, picked by itself, is its own to retire.
        let why = call(&r, &mut s, "symbol.place", json!({"item":"hill-a","pack":"elsewhere","x":90,"y":0})).unwrap_err().error.message().english();
        assert!(why.contains("terrain.hill.round"), "{why}");
    }
}

/// A map with a drawing of a pack beside ours that the pack has since retired, one alone and a fill of them. The fill goes on with that very
/// drawing, not with one of the same name from another pack; and the one alone becomes the drawing named for it, though the map asks that
/// pack for no kind of symbol, where by its kind there is none to take.
#[test]
fn a_retired_drawing_is_known_by_its_pack() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let ours: Vec<_> = host_packs().unwrap().iter().map(|p| p.as_ref().clone()).collect();
    let packs: Vec<_> = ours.into_iter().chain([retiring("anna", "own.round"), retiring("bert", "own.round")]).collect();
    let with_packs = |s: Session| s.with_look(host_look(MapKind::World).unwrap()).with_packs(packs.clone());
    let mut s = with_packs(Session::new());
    for (tool, p) in [
        ("map.new", json!({"kind":"world"})),
        ("land.fill_polygon", json!({"rings":[rect(-500.0, -500.0, 500.0, 500.0)]})),
        ("symbol.place", json!({"item":"soft-a","pack":"anna","x":0,"y":0})),
        ("scatter.fill", json!({"polygon":[rect(-200.0, 100.0, 200.0, 300.0)],"mix":[{"item":"soft-a","pack":"anna"}],"seed":4})),
    ] {
        call(&r, &mut s, tool, p).unwrap();
    }
    // As it was made when Anna's pack had the other one.
    let text = serde_json::to_string(s.map().unwrap()).unwrap().replace("\"soft-a\"", "\"hill-a\"");
    let map = serde_json::from_str::<LoadedMap>(&text).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    let mut s = with_packs(Session::with_map(map, None).unwrap());
    let all = standing(&s);
    let alone = all.iter().find(|(.., x, y)| (*x, *y) == (0, 0)).unwrap().0;
    assert!(all.len() > 3 && all.iter().all(|(_, slot, ..)| slot == "terrain.hill"), "{all:?}");

    let fill = s.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap().id().raw();
    let mix = |s: &Session| match s.map().unwrap().objects().iter().find(|o| o.id().raw() == fill).unwrap().payload() {
        Payload::FillArea(f) => f.mix.iter().map(|m| (m.symbol.clone(), m.weight)).collect::<Vec<_>>(),
        _ => panic!("a fill"),
    };
    let had = mix(&s);
    let why = call(&r, &mut s, "scatter.update", json!({"fill":fill,"mix":[{"item":"hill-a","pack":"bert"}]})).unwrap_err();
    assert!(why.error.message().english().contains("own.round") && mix(&s) == had, "{why:?}");
    call(&r, &mut s, "scatter.update", json!({"fill":fill,"mix":[{"item":"hill-a","pack":"anna","weight":3},{"slot":"terrain.hill"}]})).unwrap();
    assert_eq!(mix(&s)[0], (had[0].0.clone(), 3), "its own, as it was held");

    assert!(call(&r, &mut s, "symbol.swap", json!({"ids":[alone],"seed":5})).is_err(), "no pack the map asks has that kind");
    assert!(call(&r, &mut s, "symbol.swap", json!({"ids":[alone],"item":"hill-a","pack":"bert"})).is_err());
    call(&r, &mut s, "symbol.swap", json!({"ids":[alone],"item":"soft-a","pack":"anna"})).unwrap();
    assert!(standing(&s).iter().any(|(id, slot, ..)| *id == alone && slot == "own.round"), "{:?}", standing(&s));
}

/// What Marker keeps under a name that Pencil has only for what it lends (`place.city`, D381) is offered in no look, and refused in each.
#[test]
fn a_kept_kind_that_another_pack_names_only_for_itself_is_offered_in_no_look() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for (pack, look) in [("world-parchment", "parchment"), ("world-pencil", "graphite"), ("world-marker", "black")] {
        let mut s = session(None);
        call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
        call(&r, &mut s, "look.apply", json!({"pack":pack,"look":look})).unwrap();
        let listed = call(&r, &mut s, "symbol.list", json!({})).unwrap().value.to_string();
        assert!(listed.contains("\"settlement.walled\"") && !listed.contains("\"place.city\""), "{pack}: {listed}");
        assert!(call(&r, &mut s, "symbol.place", json!({"slot":"place.city","x":0,"y":0})).is_err(), "{pack}");
        call(&r, &mut s, "symbol.place", json!({"slot":"settlement.city","x":0,"y":0})).unwrap();
    }
}
