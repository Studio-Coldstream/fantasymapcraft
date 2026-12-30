//! The map's look (R4 K2): `look.apply`, `look.list`, and what a map is drawn in.
use fantasymapcraft_base::Explain;
use fantasymapcraft_derive::{
    Budget, Built, Content, Fonts, InOrder, Item, Lod, Notice, Paint, Partition, Role as PaintOf, SymbolDef, View, Work, build_display_list, layer_colour,
    map_colours,
};
use fantasymapcraft_doc::{CoreKind, LookOverrides, MapKind, PackRef, RefId};
use fantasymapcraft_pack::{Colour, Pack, PackLimits, Role};
use fantasymapcraft_tools::packs::{dev_world_pack, host_look, world_parchment_pack};

use super::*;

/// A pack with one World look, `frost`, whose land is `land`, and its own mountain.
fn winter(version: u32, land: &str) -> Pack {
    winter_with(version, land, include_str!("../../packs/dev-world/symbols/mountain-a.toml"))
}

pub(crate) fn winter_with(version: u32, land: &str, mountain: &str) -> Pack {
    let slot = mountain.lines().find_map(|l| l.strip_prefix("slot = ")).unwrap();
    let manifest =
        format!("format = 1\nid = \"winter\"\nversion = {version}\nname = \"Winter\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\narea_slots = [{slot}]\n");
    let look = format!(
        "id = \"frost\"\nname = \"Frost\"\nmode = \"world\"\npalette = \"development\"\n[styles.\"world.land\"]\nfill = \"{land}\"\nink = \"#102030\"\n"
    );
    let files: [(&str, &[u8]); 4] = [
        ("looks/frost.toml", look.as_bytes()),
        ("pack.toml", manifest.as_bytes()),
        ("palettes/development.toml", include_bytes!("../../packs/dev-world/palettes/development.toml")),
        ("symbols/mountain-a.toml", mountain.as_bytes()),
    ];
    Pack::load(&files, &PackLimits::default()).unwrap()
}

/// A map of one land with a mountain and a town placed by slot, as a host opens it, `packs` loaded
/// after the host's own.
fn world(packs: Vec<Pack>) -> Session {
    let r = fantasymapcraft_tools::registry().unwrap();
    let loaded = [world_parchment_pack().unwrap(), dev_world_pack().unwrap()].into_iter().chain(packs);
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(loaded);
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]})).unwrap();
    for (slot, x) in [("terrain.mountain", -60), ("settlement.town", 60)] {
        call(&r, &mut s, "symbol.place", json!({"slot":slot,"x":x,"y":0,"seed":1})).unwrap();
    }
    s
}

/// `s` with the packs named that every World map from development named, `dev-world`'s placeholder shapes among them, and not `basics`.
pub(crate) fn from_development(s: Session) -> Session {
    let map = s.map().unwrap();
    let mut packs: Vec<PackRef> = map.packs().iter().filter(|r| r.id.as_str() != "basics").cloned().collect();
    for name in ["dev-world", "development", "shores"] {
        // Those loaded here.
        let Some(p) = s.packs().iter().find(|p| p.manifest().id.as_str() == name) else { continue };
        packs.push(PackRef { id: RefId::new(name).unwrap(), version: p.manifest().version, content_hash: p.content_hash(), name: None });
    }
    let id = RefId::new("dev-world").unwrap();
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    let mut look = map.look().clone();
    look.filled_from.push(id);
    let loaded = s.packs().iter().map(|p| p.as_ref().clone());
    Session::with_map(map.with_look(look, packs).unwrap(), Some(host_look(MapKind::World).unwrap())).unwrap().with_packs(loaded)
}

/// A new map neither names the placeholder shapes nor is offered them; one from development that names them has them still.
#[test]
fn a_new_map_does_without_the_development_shapes_and_an_old_one_keeps_them() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    let names = |s: &Session| s.map().unwrap().packs().iter().any(|p| p.id.as_str() == "dev-world");
    let offered = |s: &mut Session| call(&r, s, "symbol.list", json!({"picture":false})).unwrap().value;
    assert!(!names(&s) && !offered(&mut s).to_string().contains("dev-world"), "{}", offered(&mut s));
    let tree = json!({"slot":"forest.tree","x":0,"y":100,"seed":1});
    assert!(call(&r, &mut s, "symbol.place", tree.clone()).is_err());
    assert!(call(&r, &mut s, "symbol.place", json!({"item":"tree-conifer","x":0,"y":100})).is_err());
    // Nor by the pack's name, in any way a command takes a drawing; what to use is said.
    let theirs = json!({"item":"tree-conifer","pack":"dev-world"});
    let square = json!([[[0, 0], [90, 0], [90, 90], [0, 90]]]);
    for (command, params) in
        [("symbol.place", json!({"item":"tree-conifer","pack":"dev-world","x":0,"y":100})), ("scatter.fill", json!({"polygon":square,"mix":[theirs],"seed":1}))]
    {
        let said = format!("{:?}", call(&r, &mut s, command, params).unwrap_err());
        assert!(said.contains("placeholder shapes") && said.contains("world-parchment"), "{command}: {said}");
    }
    assert!(!names(&s));

    let mut old = from_development(s);
    assert!(offered(&mut old)["packs"].as_array().unwrap().contains(&json!("dev-world")));
    call(&r, &mut old, "symbol.place", tree).unwrap();
    assert!(art(&drawn(&old)).iter().any(|a| a.starts_with("tree-")), "{:?}", art(&drawn(&old)));
    call(&r, &mut old, "look.apply", json!({"pack":"world-parchment","look":"parchment"})).unwrap();
    assert!(names(&old) && art(&drawn(&old)).iter().any(|a| a.starts_with("tree-")));
}

/// A new map of any kind names `basics` and neither the development pack nor `shores` (M3): its brushes and papers are listed from
/// there, and nothing more is taken from those by a command that names them. A map that names them goes on as before.
#[test]
fn a_new_map_takes_brushes_and_papers_from_basics_and_an_old_one_from_the_packs_it_names() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = |v: &serde_json::Value, of: &str| -> std::collections::BTreeSet<String> {
        v[of].as_array().unwrap().iter().map(|p| p["pack"].as_str().unwrap().to_owned()).collect()
    };
    let land = |brush: &str| {
        let samples: Vec<_> = (0..20).map(|i| json!({"t_ms":8.0 * f64::from(i),"x":10.0 * f64::from(i),"y":0.0,"scale":1.0})).collect();
        json!({"new":{"kind":"region","core":"world.land"},"brush":{"id":brush,"version":1},"mode":"add","input":{"device":"mouse","samples":samples}})
    };
    let basics = ["basics".to_owned()].into();
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let mut s = Session::new().with_look(host_look(kind).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
        call(&r, &mut s, "map.new", json!({"kind":kind})).unwrap();
        let named: Vec<&str> = s.map().unwrap().packs().iter().map(|p| p.id.as_str()).collect();
        assert!(named.contains(&"basics") && !named.contains(&"development") && !named.contains(&"shores"), "{kind:?}: {named:?}");
        assert_eq!(packs(&call(&r, &mut s, "brush.list", json!({})).unwrap().value, "brushes"), basics, "{kind:?}");
        if kind != MapKind::Battle {
            assert_eq!(packs(&call(&r, &mut s, "paper.list", json!({})).unwrap().value, "papers"), basics, "{kind:?}");
            assert!(call(&r, &mut s, "paper.set", json!({"pack":"development","preset":"aged"})).is_err());
            call(&r, &mut s, "paper.set", json!({"pack":"basics","preset":"aged"})).unwrap();
        }
    }
    let mut new = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut new, "map.new", json!({"kind":"world"})).unwrap();
    let said = format!("{:?}", call(&r, &mut new, "brush.stroke", land("land-rough")).unwrap_err());
    assert!(said.contains("land-beach, land-ragged, land-rocky"), "it names the brushes there are: {said}");
    assert!(new.map().unwrap().objects().is_empty());
    call(&r, &mut new, "brush.stroke", land("land-rocky")).unwrap();

    let mut old = from_development(new);
    let listed = packs(&call(&r, &mut old, "brush.list", json!({})).unwrap().value, "brushes");
    assert!(listed.contains("development") && listed.contains("shores"), "{listed:?}");
    call(&r, &mut old, "brush.stroke", land("land-rough")).unwrap();
    call(&r, &mut old, "paper.set", json!({"pack":"development","preset":"aged"})).unwrap();
}

pub(crate) fn drawn(s: &Session) -> Built {
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.view().1, map, packs: s.packs(), fonts: s.fonts().unwrap_or(Fonts::none()), workers: &InOrder };
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    build_display_list(view, s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), &mut work).unwrap()
}

/// What a list draws, whichever view it is of.
pub(crate) fn shown(built: &Built) -> String {
    format!("{:?} {:?}", built.list.items(), built.list.defs())
}

/// Whether `colour` fills something on the list.
fn fills(built: &Built, colour: [u8; 3]) -> bool {
    fn any(items: &[Item], c: [u8; 3]) -> bool {
        items.iter().any(|i| match i {
            Item::Group { items, .. } => any(items, c),
            Item::Path { paint: Paint::Solid(p), .. } => p.0[..3] == c,
            _ => false,
        })
    }
    any(built.list.items(), colour)
}

/// The ids of the symbols drawn.
fn art(built: &Built) -> Vec<String> {
    let mut ids: Vec<String> =
        built.list.defs().symbols().iter().filter_map(|s| if let SymbolDef::Art(a) = s { Some(a.id().as_str().to_owned()) } else { None }).collect();
    ids.sort();
    ids
}

fn frost(r: &Registry, s: &mut Session) -> Outcome {
    call(r, s, "look.apply", json!({"pack":"winter","look":"frost"})).unwrap()
}

#[test]
fn a_look_applied_draws_the_map_and_one_undo_puts_the_old_one_back() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(vec![winter(1, "#a0b0c0")]);
    let before = drawn(&s);
    let objects: Vec<_> = s.map().unwrap().objects().iter().cloned().collect();
    let named = |s: &mut Session| {
        let looks = call(&r, s, "look.list", json!({})).unwrap().value["looks"].as_array().unwrap().clone();
        let current: Vec<String> = looks.iter().filter(|l| l["current"] == true).map(|l| l["look"].as_str().unwrap().to_owned()).collect();
        (looks.len(), current)
    };
    assert_eq!(named(&mut s), (2, vec!["parchment".to_owned()]));
    assert!(!fills(&before, [0xa0, 0xb0, 0xc0]));

    let out = frost(&r, &mut s);
    assert_eq!(out.value["changed"], true);
    let after = drawn(&s);
    assert!(fills(&after, [0xa0, 0xb0, 0xc0]), "the land in the look's colour");
    assert!(art(&after).contains(&"mountain-a".to_owned()) && !art(&before).contains(&"mountain-a".to_owned()), "the look's own mountain: {:?}", art(&after));
    assert!(after.notices.iter().all(|n| !matches!(n, Notice::OtherLook { .. } | Notice::OtherLookVersion { .. })), "{:?}", after.notices);
    assert_eq!(named(&mut s), (2, vec!["frost".to_owned()]));
    // A town it has none for is drawn from another pack, and said.
    assert_eq!(out.value["other_slots"], json!(["settlement.town"]));
    assert!(out.notices.iter().any(|n| n.english().contains("Town")));
    assert_eq!(s.map().unwrap().objects().iter().cloned().collect::<Vec<_>>(), objects, "no object changes");

    assert_eq!(frost(&r, &mut s).value["changed"], false);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert!(shown(&drawn(&s)) == shown(&before), "drawn as before");
    assert_eq!(named(&mut s).1, ["parchment"]);
}

#[test]
fn a_look_is_kept_with_the_map_and_a_missing_one_is_said() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(vec![winter(1, "#a0b0c0")]);
    frost(&r, &mut s);
    let list = shown(&drawn(&s));
    let reopen = |packs: Vec<Pack>| {
        let loaded = [world_parchment_pack().unwrap(), dev_world_pack().unwrap()].into_iter().chain(packs);
        Session::with_map(s.map().unwrap().clone(), Some(host_look(MapKind::World).unwrap())).unwrap().with_packs(loaded)
    };
    assert!(shown(&drawn(&reopen(vec![winter(1, "#a0b0c0")]))) == list);

    let mut gone = reopen(Vec::new());
    assert_eq!(call(&r, &mut gone, "look.list", json!({})).unwrap().value["missing"], json!({"pack":"winter","look":"frost"}));
    let without = drawn(&gone);
    let said = |b: &Built| b.notices.iter().map(|n| n.message().english()).collect::<Vec<_>>().join("\n");
    assert!(said(&without).contains("winter/frost"), "{}", said(&without));
    assert!(!fills(&without, [0xa0, 0xb0, 0xc0]));

    // Another version of the pack stands in, and is named; the one the map lists comes first.
    let next = winter(2, "#c0a0b0");
    let (named, shows) = (Content::of(&winter(1, "#a0b0c0")), Content::of(&next));
    let newer = drawn(&reopen(vec![next]));
    assert!(fills(&newer, [0xc0, 0xa0, 0xb0]));
    assert!(newer.notices.contains(&Notice::OtherLookVersion { look: "Frost".into(), named, drawn: shows }), "{}", said(&newer));
    let mut both = reopen(vec![winter(2, "#c0a0b0"), winter(1, "#a0b0c0")]);
    assert!(shown(&drawn(&both)) == list);
    assert_eq!(frost(&r, &mut both).value["changed"], false, "applied again, the map keeps the version it lists");
}

/// #992: with only another version of the map's pack loaded, its looks are listed, the map's own as current; one applied is
/// listed with the map in the version it is from, said, and one undo step brings the old one back.
#[test]
fn a_look_applied_on_a_map_from_an_earlier_version_names_the_loaded_one() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut old = world(vec![winter(1, "#a0b0c0")]);
    frost(&r, &mut old);
    let loaded = || [world_parchment_pack().unwrap(), dev_world_pack().unwrap(), winter(2, "#c0a0b0")];
    let mut s = Session::with_map(old.map().unwrap().clone(), Some(host_look(MapKind::World).unwrap())).unwrap().with_packs(loaded());
    let named = |s: &Session| s.map().unwrap().packs().iter().find(|p| p.id.as_str() == "winter").map(|p| p.version);
    let listed = call(&r, &mut s, "look.list", json!({})).unwrap().value;
    let own = listed["looks"].as_array().unwrap().iter().find(|l| l["pack"] == "winter").unwrap();
    assert_eq!((&own["current"], &own["version"]), (&json!(true), &json!(2)), "{listed}");
    let before = hash(&s);

    // Another pack's look leaves the listed version as it is: nothing is taken from it.
    call(&r, &mut s, "look.apply", json!({"pack":"world-parchment","look":"parchment"})).unwrap();
    assert_eq!(named(&s), Some(1));
    let out = frost(&r, &mut s);
    assert_eq!((named(&s), &out.value["version"]), (Some(2), &json!(2)));
    let said = out.notices.iter().map(|n| n.english()).collect::<Vec<_>>().join(" ");
    assert!(said.contains("version 1") && said.contains("version 2") && said.contains("Winter"), "{said}");
    let shown = drawn(&s);
    assert!(fills(&shown, [0xc0, 0xa0, 0xb0]) && !shown.notices.iter().any(|n| matches!(n, Notice::OtherLookVersion { .. })), "{:?}", shown.notices);
    assert!(frost(&r, &mut s).notices.iter().all(|n| !n.english().contains("version 1")), "said once");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(named(&s), Some(1), "the old version is named again");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

/// #992: symbols a map takes by slot from a pack other than its look's, in a version it was not made with, are said once,
/// however many there are; a pack that gave nothing is not.
#[test]
fn symbols_from_another_version_of_a_pack_that_fills_the_look_are_said_once() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = from_development(world(Vec::new()));
    for x in [0, 100] {
        call(&r, &mut s, "symbol.place", json!({"slot":"forest.tree","x":x,"y":100,"seed":1})).unwrap();
    }
    let notices = |s: &Session| drawn(s).notices.iter().filter(|n| matches!(n, Notice::OtherPackVersion { .. })).cloned().collect::<Vec<_>>();
    assert!(notices(&s).is_empty());
    let map = s.map().unwrap();
    assert!(map.look().filled_from.iter().any(|p| p.as_str() == "dev-world"), "{:?}", map.look().filled_from);
    let mut packs = map.packs().to_vec();
    let dev = packs.iter_mut().find(|p| p.id.as_str() == "dev-world").unwrap();
    let drawn_version = dev.version;
    (dev.version, dev.content_hash) = (drawn_version + 1, [7; 32]);
    let reopened = |map| Session::with_map(map, s.look().cloned()).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone()));
    let mut old = reopened(map.with_look(map.look().clone(), packs).unwrap());
    let said = notices(&old);
    assert!(
        matches!(said.as_slice(), [Notice::OtherPackVersion { named, drawn, .. }] if (named.version, drawn.version) == (drawn_version + 1, drawn_version)),
        "{said:?}"
    );
    let trees = call(&r, &mut old, "object.list", json!({})).unwrap().value;
    let trees: Vec<_> = trees["objects"].as_array().unwrap().iter().filter(|o| o["name"] == "forest.tree").map(|o| o["id"].clone()).collect();
    assert_eq!(trees.len(), 2);
    call(&r, &mut old, "object.delete", json!({"ids":trees})).unwrap();
    assert!(notices(&old).is_empty(), "nothing is taken from it now: {:?}", notices(&old));
}

#[test]
fn look_apply_counts_what_stays_and_refuses_looks_it_cannot_draw() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = from_development(world(vec![winter(1, "#a0b0c0")]));
    call(&r, &mut s, "symbol.place", json!({"item":"mountain-b","pack":"dev-world","x":0,"y":80})).unwrap();
    let listed = call(&r, &mut s, "object.list", json!({})).unwrap().value;
    let town = listed["objects"].as_array().unwrap().iter().find(|o| o["name"] == "settlement.town").unwrap()["id"].clone();
    call(&r, &mut s, "object.restyle", json!({"ids":[town],"role":"ink","colour":"#ff0000"})).unwrap();
    let kept = hash(&s);
    for params in [json!({"pack":"winter","look":"thaw"}), json!({"pack":"summer","look":"frost"}), json!({"pack":"dev-world","look":"development"}), json!({})]
    {
        assert!(call(&r, &mut s, "look.apply", params.clone()).is_err(), "{params}");
    }
    assert_eq!(hash(&s), kept);
    let out = frost(&r, &mut s).value;
    assert_eq!((&out["pinned"], &out["own_colours"]), (&json!(1), &json!(1)));
    assert!(art(&drawn(&s)).contains(&"mountain-b".to_owned()), "a symbol picked by hand stays");
}

/// Two versions of a pack may hold the same look beside other symbols: the listed one's are drawn.
#[test]
fn a_look_two_versions_share_is_drawn_with_the_listed_versions_symbols() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let wide = include_str!("../../packs/dev-world/symbols/mountain-a.toml").replace("default_size = 6144", "default_size = 12288");
    let mut s = world(vec![winter_with(2, "#a0b0c0", &wide)]);
    frost(&r, &mut s);
    let list = shown(&drawn(&s));
    let loaded = [winter(1, "#a0b0c0"), winter_with(2, "#a0b0c0", &wide), world_parchment_pack().unwrap(), dev_world_pack().unwrap()];
    let both = Session::with_map(s.map().unwrap().clone(), None).unwrap().with_packs(loaded);
    assert!(shown(&drawn(&both)) == list);
}

/// A scale is checked against the symbols the look draws, not those of the first pack loaded.
#[test]
fn sizes_are_checked_on_the_looks_own_symbols() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let huge = include_str!("../../packs/dev-world/symbols/mountain-a.toml").replace("default_size = 6144", "default_size = 4194304");
    let mut s = world(vec![winter_with(1, "#a0b0c0", &huge)]);
    let mut other = s.clone();
    assert!(call(&r, &mut other, "map.set_content_scale", json!({"scale": 64.0})).is_ok());
    frost(&r, &mut s);
    assert!(call(&r, &mut s, "map.set_content_scale", json!({"scale": 64.0})).is_err());
}

/// Pencil files its places under names of its own; its theme says which of a map's slots they fill.
#[test]
fn pencil_draws_a_map_made_in_parchment_with_its_own_places() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]})).unwrap();
    let theme = fantasymapcraft_tools::packs::world_pencil_pack().unwrap();
    let slots: Vec<String> = theme.themes().flat_map(|t| t.slots.keys()).map(|s| s.as_str().to_owned()).collect();
    assert!(slots.iter().any(|s| s == "settlement.town"));
    for (i, slot) in slots.iter().map(String::as_str).chain(["terrain.mountain", "tree.conifer"]).enumerate() {
        call(&r, &mut s, "symbol.place", json!({"slot":slot,"x":-250 + 45 * i as i64,"y":0,"seed":1})).unwrap();
    }
    let parchment = drawn(&s);
    let out = call(&r, &mut s, "look.apply", json!({"pack":"world-pencil","look":"graphite"})).unwrap();
    assert_eq!(out.value["other_slots"], json!([]), "every one has a pencil drawing");
    let pencil = drawn(&s);
    // Ids repeat between the packs, so the drawings themselves are compared.
    let own = |d: &SymbolDef| matches!(d, SymbolDef::Art(a) if theme.symbol(a.id()) == Some(a));
    assert!(pencil.list.defs().symbols().iter().all(own), "{:?}", art(&pencil));
    assert!(!parchment.list.defs().symbols().iter().any(own), "{:?}", art(&parchment));
    assert!(pencil.notices.iter().all(|n| !matches!(n, Notice::PatternGrey { .. } | Notice::OtherLook { .. })), "{:?}", pencil.notices);
    // A hand-picked one of the pack's own town drawings may stand in a town's place.
    let town = call(&r, &mut s, "object.list", json!({})).unwrap().value;
    let town = town["objects"].as_array().unwrap().iter().find(|o| o["name"] == "settlement.town").unwrap()["id"].clone();
    call(&r, &mut s, "symbol.swap", json!({"ids":[town],"item":"town.2","pack":"world-pencil"})).unwrap();
    assert!(call(&r, &mut s, "symbol.swap", json!({"ids":[town],"item":"city.1","pack":"world-pencil"})).is_err());
    // It is still a town: counted as one, swapped for another pack's, and drawn by every look again.
    let used = |s: &mut Session| call(&r, s, "symbol.used", json!({})).unwrap().value["slots"].to_string();
    assert!(used(&mut s).contains("settlement.town") && !used(&mut s).contains("place.town"), "{}", used(&mut s));
    call(&r, &mut s, "symbol.swap", json!({"ids":[town],"item":"town.1","pack":"world-parchment"})).unwrap();
    call(&r, &mut s, "symbol.swap", json!({"ids":[town],"item":"town.1","pack":"world-pencil"})).unwrap();
    call(&r, &mut s, "symbol.swap", json!({"ids":[town],"seed":3})).unwrap();
    call(&r, &mut s, "look.apply", json!({"pack":"world-parchment","look":"parchment"})).unwrap();
    assert!(!drawn(&s).list.defs().symbols().iter().any(own));
    // The pack's own name for its towns is not a kind of symbol a map can store.
    assert!(call(&r, &mut s, "symbol.place", json!({"slot":"place.town","x":0,"y":0})).is_err());
}

/// Marker stands beside the other looks (D279): a new map is still Parchment's; a map given Marker is drawn wholly in its
/// own drawings, told of a kind it has none for, and given its old look again is the map it was.
#[test]
fn marker_draws_a_map_in_its_own_drawings_and_leaves_it_as_it_was() {
    use fantasymapcraft_tools::packs::{MARKER_LOOK, PARCHMENT_LOOK, WORLD_MARKER, WORLD_PARCHMENT, world_marker_pack};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    let first = s.map().unwrap().look().uniform_look().unwrap().clone();
    assert_eq!((first.pack.as_str(), first.id.as_str()), (WORLD_PARCHMENT, PARCHMENT_LOOK), "a new map's look is what it was");
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-900,-300],[900,-300],[900,300],[-900,300]]]})).unwrap();
    call(&r, &mut s, "river.draw", json!({"steps":[[0,280],[20,100],[0,-100]],"seed":1})).unwrap();
    let marker = world_marker_pack().unwrap();
    let lent = marker.themes().flat_map(|t| t.slots.keys());
    let filed = marker.symbols().map(|s| s.slot()).filter(|slot| !marker.only_lent(slot, fantasymapcraft_pack::Mode::World));
    // Not what it keeps for maps that have it: nothing new is given that.
    let offered = lent.chain(filed).map(|s| s.as_str()).filter(|slot| marker.instead_of(slot).is_none());
    let slots: std::collections::BTreeSet<String> = offered.map(str::to_owned).collect();
    for (i, slot) in slots.iter().enumerate() {
        call(&r, &mut s, "symbol.place", json!({"slot":slot,"x":-850 + 60 * i as i64,"y":0,"seed":i})).unwrap();
    }
    let parchment = drawn(&s);
    let marked = json!({"pack":WORLD_MARKER,"look":MARKER_LOOK});
    let out = call(&r, &mut s, "look.apply", marked.clone()).unwrap();
    assert_eq!(out.value["other_slots"], json!([]), "every one has a marker drawing");
    let own = |d: &SymbolDef| matches!(d, SymbolDef::Art(a) if marker.symbol(a.id()) == Some(a));
    assert!(drawn(&s).list.defs().symbols().iter().all(own), "{:?}", art(&drawn(&s)));
    call(&r, &mut s, "look.apply", json!({"pack":WORLD_PARCHMENT,"look":PARCHMENT_LOOK})).unwrap();
    assert!(shown(&drawn(&s)) == shown(&parchment), "the old look draws it as before");
    // A kind it has no drawing for.
    call(&r, &mut s, "symbol.place", json!({"slot":"tree.dry","x":0,"y":200})).unwrap();
    assert_eq!(call(&r, &mut s, "look.apply", marked).unwrap().value["other_slots"], json!(["tree.dry"]));
}

/// The files of `world-$pack` named, as a pack has them.
macro_rules! kept {
    ($pack:literal: $($file:literal)*) => {
        [$((concat!($file, ".toml"), include_bytes!(concat!("../../../../packs/world-", $pack, "/", $file, ".toml")) as &[u8])),*]
    };
}

/// New kinds of mountain, hill and tree stand beside the older ones (D274, D285): a map of mountains and hills, placed and filled, is
/// drawn as by the packs of before, which had no others, and the new kinds draw only drawings of their own.
#[test]
fn low_mountains_and_soft_hills_leave_the_mountains_and_hills_of_a_map_as_they_were() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let made = |pack: Pack, kinds: [&str; 2]| {
        let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs([pack]);
        call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
        call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-400,-400],[400,-400],[400,400],[-400,400]]]})).unwrap();
        for i in 0..24 {
            call(&r, &mut s, "symbol.place", json!({"slot":kinds[i % 2],"x":-380 + 30 * i as i64,"y":-300,"seed":i})).unwrap();
        }
        let area = crate::scatter::rect(-300.0, -200.0, 300.0, 300.0);
        call(&r, &mut s, "scatter.fill", json!({"polygon":[area],"mix":[{"slot":kinds[0],"weight":2},{"slot":kinds[1]}],"seed":3})).unwrap();
        drawn(&s)
    };
    let pencil = kept!("pencil": "palettes/pencil-graphite" "palettes/pencil-ink" "symbols/hill.1" "symbols/hill.2" "symbols/hill.3" "symbols/hill.4" "symbols/mountain.1" "symbols/mountain.2" "symbols/mountain.3" "symbols/mountain.4");
    let parchment = kept!("parchment": "palettes/parchment" "palettes/parchment-print" "symbols/hill.1" "symbols/hill.2" "symbols/hill.3" "symbols/hill.4" "symbols/hill.5" "symbols/hill.6" "symbols/mountain.1" "symbols/mountain.2" "symbols/mountain.3" "symbols/mountain.4" "symbols/mountain.5" "symbols/mountain.6");
    let now = [fantasymapcraft_tools::packs::world_pencil_pack().unwrap(), world_parchment_pack().unwrap()];
    for (now, files) in now.into_iter().zip([&pencil[..], &parchment[..]]) {
        let id = now.manifest().id.as_str().to_owned();
        let manifest = format!(
            "format = 1\nid = \"{id}\"\nversion = 1\nname = \"Before\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\narea_slots = [\"terrain.hill\", \"terrain.mountain\"]\n"
        );
        let files: Vec<(&str, &[u8])> = [("pack.toml", manifest.as_bytes())].into_iter().chain(files.iter().copied()).collect();
        let before = made(Pack::load(&files, &PackLimits::default()).unwrap(), ["terrain.mountain", "terrain.hill"]);
        let after = made(now.clone(), ["terrain.mountain", "terrain.hill"]);
        assert_eq!(art(&before), art(&after), "{id}: the same drawings");
        assert!(shown(&before) == shown(&after), "{id}: in the same places");
        let trees = made(now.clone(), ["tree.broadleaf", "tree.conifer"]);
        for kinds in [["terrain.mountain.low", "terrain.hill.soft"], ["terrain.hill.bold", "tree.broadleaf.open"]] {
            let new = art(&made(now.clone(), kinds));
            assert!(!new.is_empty() && new.iter().all(|a| !art(&after).contains(a) && !art(&trees).contains(a)), "{id}: {new:?}");
        }
    }
}

/// Low mountains are one kind with ten drawings (D289): every look draws a range of them from the four and from the six shapes
/// alike, one that borrows them from another pack too, and never one of the hatched, a kind of their own (D300); the list names
/// the ten under that kind alone.
#[test]
fn low_mountains_are_drawn_from_all_their_drawings_in_every_look() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    for i in 0..60 {
        call(&r, &mut s, "symbol.place", json!({"slot":"terrain.mountain.low","x":-600 + 20 * i,"y":0,"seed":i})).unwrap();
    }
    for (pack, look) in [("world-parchment", "parchment"), ("world-pencil", "graphite"), ("world-pencil", "ink"), ("world-marker", "black")] {
        call(&r, &mut s, "look.apply", json!({"pack":pack,"look":look})).unwrap();
        let (six, four): (Vec<String>, Vec<String>) = art(&drawn(&s)).into_iter().partition(|a| a.starts_with("low-mountain-more"));
        assert!(six.len() > 3 && four.len() > 2, "{look}: {six:?}, {four:?}");
        assert!(!four.iter().any(|a| a.contains("hatched")), "{look}: {four:?}");
        let listed = call(&r, &mut s, "symbol.list", json!({"picture":false})).unwrap().value;
        let kinds = listed["slots"].as_array().unwrap().iter().filter(|e| e["slot"].as_str().unwrap().starts_with("terrain.mountain.low"));
        let own = ["terrain.mountain.low.fine", "terrain.mountain.low.hatched.short"];
        let low: Vec<&Value> = kinds.filter(|e| !own.contains(&e["slot"].as_str().unwrap())).collect();
        assert!(low.len() == 1 && low[0]["variants"].as_u64().unwrap() as usize >= six.len() + four.len(), "{look}: {low:?}");
    }
}

/// What is listed under a kind that fills areas fills one when it is picked by itself, also a drawing filed under a name of the
/// pack's own; one listed under a kind that does not is refused.
#[test]
fn a_drawing_picked_by_itself_fills_what_its_kind_fills() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]})).unwrap();
    for slot in ["terrain.mountain.low", "tree.dry", "settlement.village.clustered"] {
        let listed = call(&r, &mut s, "symbol.list", json!({"slot":slot,"picture":false})).unwrap().value;
        for symbol in listed["symbols"].as_array().unwrap() {
            let fill = json!({"mix":[{"item":symbol["item"]}],"polygon":[[[-90,-90],[90,-90],[90,90],[-90,90]]],"seed":1});
            let filled = call(&r, &mut s, "scatter.fill", fill);
            assert_eq!(filled.is_ok(), listed["fills_areas"] == true, "{slot} {symbol}: {:?}", filled.err());
        }
    }
}

/// A bridge and a settlement placed without a layer go where the roads are, over the road, by their kind or as one drawing; other
/// symbols go where they went, and a layer that is given is taken.
#[test]
fn a_bridge_is_placed_over_the_roads() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[-200,0],[200,0]]})).unwrap();
    let bridges = call(&r, &mut s, "symbol.list", json!({"slot":"landmark.bridge","picture":false})).unwrap().value;
    let towns = call(&r, &mut s, "symbol.list", json!({"slot":"settlement.town","picture":false})).unwrap().value;
    let mut placed = |params: Value| {
        let id = call(&r, &mut s, "symbol.place", params).unwrap().value["ids"]["object"].as_u64().unwrap();
        let id = fantasymapcraft_base::ObjectId::from_raw(id).unwrap();
        s.map().unwrap().layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&id))).unwrap().kind
    };
    for (what, want) in [
        (json!({"slot":"landmark.bridge"}), CoreKind::WorldPlaces),
        (json!({"slot":"landmark.bridge.timber"}), CoreKind::WorldPlaces),
        (json!({"item":bridges["symbols"][0]["item"]}), CoreKind::WorldPlaces),
        (json!({"slot":"landmark.bridge","core":"world.terrain"}), CoreKind::WorldTerrain),
        (json!({"slot":"landmark.windmill"}), CoreKind::WorldTerrain),
        (json!({"slot":"settlement.town"}), CoreKind::WorldPlaces),
        (json!({"item":towns["symbols"][0]["item"]}), CoreKind::WorldPlaces),
        (json!({"slot":"settlement.town","core":"world.terrain"}), CoreKind::WorldTerrain),
    ] {
        let mut params = what.clone();
        (params["x"], params["y"]) = (json!(0), json!(0));
        assert_eq!(placed(params), want, "{what}");
    }
}

/// The outline of every name in one text style is made another at once, but for a name with one of its own, in one step; in ems, so
/// a small name's is thinner than the look's; and the look's comes back.
#[test]
fn the_outline_of_a_text_style_is_the_maps_own() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    s = s.with_fonts(super::label::test_fonts());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "label.add", json!({"text":"Rand","style":"names.water","size":20,"anchor":{"point":[0,0]}})).unwrap();
    call(&r, &mut s, "label.add", json!({"text":"Rand","style":"names.water","size":20,"anchor":{"point":[0,200]},"overrides":{"halo":"wide"}})).unwrap();
    call(&r, &mut s, "label.add", json!({"text":"Rand","size":20,"anchor":{"point":[0,400]}})).unwrap();
    // How high each name is with its outline, by where it stands.
    let heights = |s: &Session| {
        let map = s.map().unwrap();
        let view = View { id: s.view().1, map, packs: s.packs(), fonts: super::label::test_fonts(), workers: &InOrder };
        let cancel = CancelToken::new();
        let built = build_display_list(
            view,
            s.look().unwrap(),
            Lod::FULL,
            map.meta().extent,
            &Partition::none(),
            &mut Work::new(Budget::default(), &cancel, &NoProgress),
        )
        .unwrap();
        let mut found = std::collections::BTreeMap::new();
        let mut open: Vec<&Item> = built.list.items().iter().filter(|i| matches!(i, Item::Group { layer: CoreKind::WorldNames, .. })).collect();
        while let Some(item) = open.pop() {
            match item {
                Item::Group { items, .. } => open.extend(items),
                Item::Path { geom, .. } => {
                    let b = geom.bounds().unwrap();
                    found.insert((b.min().y + b.max().y) / 2 / (100 * 1024), b.max().y - b.min().y);
                }
                _ => {}
            }
        }
        found.into_values().collect::<Vec<_>>()
    };
    let (before, was) = (heights(&s), s.map().unwrap().semantic_hash());
    assert_eq!(before.len(), 3);
    let out = call(&r, &mut s, "look.outline", json!({"style":"names.water","halo":"thin"})).unwrap().value;
    let thin = heights(&s);
    assert!(out["changed"] == true && thin[0] < before[0] && thin[1..] == before[1..], "{before:?} {thin:?}");
    call(&r, &mut s, "look.outline", json!({"style":"names.water","halo":"none"})).unwrap();
    assert_eq!(heights(&s).len(), 2, "none for the one without its own");
    call(&r, &mut s, "look.outline", json!({"style":"names.water","halo":"style"})).unwrap();
    assert_eq!((heights(&s), s.map().unwrap().semantic_hash()), (before.clone(), was));
    assert!(call(&r, &mut s, "look.outline", json!({"style":"names.nowhere","halo":"thin"})).is_err());

    // How many look otherwise and how many keep their own is told; one asked to follow gives its own up, in the same step.
    let out = call(&r, &mut s, "look.outline", json!({"style":"names.water","halo":"thin"})).unwrap().value;
    assert_eq!((&out["names"], &out["own"]), (&json!(1), &json!(1)));
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    let ids: Vec<u64> = s.map().unwrap().layer(CoreKind::WorldNames).unwrap().nodes[0].objects().iter().map(|id| id.raw()).collect();
    let out = call(&r, &mut s, "look.outline", json!({"style":"names.water","halo":"thin","follow":[ids[1]]})).unwrap().value;
    assert_eq!((&out["names"], &out["own"]), (&json!(2), &json!(0)));
    let same = heights(&s);
    assert!(same[0] == same[1] && same[0] == thin[0], "both have the map's: {same:?}");
    let again = json!({"style":"names.water","halo":"thin","follow":[ids[0], ids[1]]});
    assert_eq!(call(&r, &mut s, "look.outline", again).unwrap().value["changed"], false);
    assert!(call(&r, &mut s, "look.outline", json!({"style":"names.water","halo":"wide","follow":[ids[2]]})).is_err(), "a name in another style");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!((heights(&s), s.map().unwrap().semantic_hash()), (before, was), "one step");
}

/// `symbol.used` counts a placed symbol under the slot the map names, though its look draws another slot
/// with the same symbols: Pencil's one rose is both compasses.
#[test]
fn symbol_used_counts_a_slot_by_its_name_where_two_slots_share_their_drawings() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "look.apply", json!({"pack":"world-pencil","look":"ink"})).unwrap();
    for (n, slot) in ["ornament.compass.plain", "ornament.compass.ornate"].into_iter().enumerate() {
        call(&r, &mut s, "symbol.place", json!({"slot":slot,"x":0,"y":0})).unwrap();
        let used = call(&r, &mut s, "symbol.used", json!({})).unwrap().value;
        let slots = used["slots"].as_array().unwrap();
        assert!(slots.len() == n + 1 && slots.iter().any(|e| e["slot"] == slot && e["placed"] == 1), "{slot}: {used}");
    }
}

/// Ink is Graphite's drawings in another paint: its tone is dots, drawn and not a flat grey, and the
/// same ones in a picture of any size.
#[test]
fn pencils_ink_look_draws_the_same_symbols_with_dots_alike_at_every_size() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]})).unwrap();
    for i in 0..6 {
        let slot = ["terrain.range.middle", "terrain.hill", "tree.broadleaf"][i % 3];
        call(&r, &mut s, "symbol.place", json!({"slot":slot,"x":-200 + 80 * i as i64,"y":0,"seed":i})).unwrap();
    }
    let mut look = |id: &str| {
        call(&r, &mut s, "look.apply", json!({"pack":"world-pencil","look":id})).unwrap();
        drawn(&s)
    };
    let (graphite, ink) = (look("graphite"), look("ink"));
    assert_eq!(art(&ink), art(&graphite));
    assert!(ink.notices.iter().all(|n| !matches!(n, Notice::PatternGrey { .. })), "{:?}", ink.notices);
    let polygons = |b: &Built| {
        let parts = b.list.defs().symbols().iter().filter_map(|d| if let SymbolDef::Art(a) = d { Some(a.parts()) } else { None }).flatten();
        let shade = parts.filter(|p| p.role == fantasymapcraft_pack::Role::Shade);
        shade.map(|p| if let fantasymapcraft_pack::Geometry::Fill(r) = &p.geometry { r.polygons().len() } else { 0 }).sum::<usize>()
    };
    assert!(polygons(&ink) > 4 * polygons(&graphite), "{} and {}", polygons(&ink), polygons(&graphite));

    // Each pixel of the smaller picture is the mean of the four of the larger: the same dots.
    let area = fantasymapcraft_geom::GridRect::new(
        fantasymapcraft_geom::GridPoint::new(-64 * 1024, -96 * 1024),
        fantasymapcraft_geom::GridPoint::new(64 * 1024, 32 * 1024),
    );
    let picture = |px: u32| {
        use fantasymapcraft_derive::{Backend, Output, Target};
        match fantasymapcraft_render::CpuBackend.render(&ink.list, Target::raster(area, px, px).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
            Output::Pixels(p) => p,
            _ => panic!("a raster"),
        }
    };
    let (small, large) = (picture(512), picture(1024));
    let green = |p: &fantasymapcraft_derive::Pixels, x: usize, y: usize, side: usize| i64::from(p.rgba()[4 * (y * side + x) + 1]);
    let (mut off, mut dark) = (0, 0);
    for (x, y) in (0..512).flat_map(|y| (0..512).map(move |x| (x, y))) {
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(i, j)| green(&large, 2 * x + i, 2 * y + j, 1024)).sum::<i64>() / 4;
        off += (green(&small, x, y, 512) - four).abs();
        dark += 0xf6 - four;
    }
    assert!(dark > 0 && 50 * off < dark, "the two sizes differ by {off} of {dark}");
}

/// The map's own colour for a role is drawn by all that the look draws in it (the layer, symbols'
/// parts), over any look, until it is reset; one undo step each.
#[test]
fn a_map_colour_changes_all_that_is_drawn_in_it_and_outlives_the_look() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(vec![winter(1, "#a0b0c0")]);
    let of = |s: &mut Session, role: &str| {
        let list = call(&r, s, "look.colours", json!({})).unwrap().value["colours"].as_array().unwrap().clone();
        list.into_iter().find(|c| c["role"] == role).unwrap()
    };
    let painted = |built: &Built, role: Role| {
        fn all(items: &[Item], role: Role, out: &mut Vec<Option<Paint>>) {
            for i in items {
                match i {
                    Item::Group { items, .. } => all(items, role, out),
                    Item::Instance { paints, .. } => out.push(paints.paint(role)),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        all(built.list.items(), role, &mut out);
        out
    };
    let (kept, was) = (hash(&s), drawn(&s));
    let set = call(&r, &mut s, "look.recolour", json!({"role":"ground","colour":"#12ab34"})).unwrap().value;
    assert_eq!(set["changed"], json!(true));
    let now = drawn(&s);
    assert!(!fills(&was, [0x12, 0xab, 0x34]) && fills(&now, [0x12, 0xab, 0x34]), "the land");
    let grounds = painted(&now, Role::Ground);
    assert!(grounds.len() == 2 && grounds.iter().all(|p| *p == Some(Paint::Solid(Colour([0x12, 0xab, 0x34, 255])))), "{grounds:?}");
    assert_eq!(painted(&now, Role::Ink), painted(&was, Role::Ink), "nothing else");
    assert!(now.notices.iter().all(|n| was.notices.contains(n)), "{:?}", now.notices);
    let c = of(&mut s, "ground");
    assert!(c["own"] == json!(true) && c["colour"] == json!("#12ab34") && c["look"] != c["colour"], "{c}");

    assert_eq!(frost(&r, &mut s).value["map_colours"], json!(["ground"]));
    assert!(fills(&drawn(&s), [0x12, 0xab, 0x34]), "over another look too");
    call(&r, &mut s, "history.undo", json!({})).unwrap();

    for wrong in
        [json!({"role":"street","colour":"#ffffff"}), json!({"role":"ground","colour":"#ffffff80"}), json!({"colour":"#ffffff"}), json!({"role":"ink"})]
    {
        assert!(call(&r, &mut s, "look.recolour", wrong.clone()).is_err(), "{wrong}");
    }
    call(&r, &mut s, "look.recolour", json!({"role":"sea","colour":"#445566"})).unwrap();
    call(&r, &mut s, "look.recolour", json!({"reset":true})).unwrap();
    assert_eq!((hash(&s), shown(&drawn(&s))), (kept, shown(&was)), "the look's colours are back");
}

/// Every shipped look paints its layers in its own palette's colours, so a map's colour and the
/// layer it stands for are one colour before it is changed, and change together.
#[test]
fn a_shipped_looks_layers_are_in_its_palettes_colours() {
    let none = LookOverrides::default();
    let packs: Vec<_> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
    let mut seen = 0;
    for look in packs.iter().flat_map(|p| p.looks().filter(|l| p.look_palette(l).is_some())) {
        for c in map_colours(&packs, look, &none) {
            let own = LookOverrides::default().with_colour(RefId::new(c.role.as_str()).unwrap(), [1, 2, 3, 255]).unwrap();
            for (&layer, role) in CoreKind::ALL.iter().flat_map(|k| [(k, PaintOf::Fill), (k, PaintOf::Ink)]) {
                let plain = layer_colour(look, &none, layer, role);
                if plain.is_some() && layer_colour(look, &own, layer, role) != plain {
                    assert_eq!(plain, c.look, "{} {layer:?} {role:?} {:?}", look.name, c.role);
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 10, "{seen}");
}

/// #787 (D251): a colour kept with the map stays a value on what is painted in it; changing it
/// repaints that only when asked to follow, in one undo step, and a lock keeps what it holds.
#[test]
fn a_kept_colour_repaints_what_is_painted_in_it_only_when_followed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    let ids: Vec<u64> = s
        .map()
        .unwrap()
        .objects()
        .iter()
        .filter(|o| matches!(o.content().payload, fantasymapcraft_doc::Payload::Instance { .. }))
        .map(|o| o.id().raw())
        .collect();
    assert_eq!(ids.len(), 2);
    call(&r, &mut s, "look.keep_colour", json!({"name":"Moss","colour":"#6d7c49"})).unwrap();
    call(&r, &mut s, "object.restyle", json!({"ids":ids,"role":"ink","colour":"#6d7c49"})).unwrap();
    call(&r, &mut s, "look.recolour", json!({"role":"sea","colour":"#6d7c49"})).unwrap();
    call(&r, &mut s, "object.set_locked", json!({"ids":[ids[1]],"locked":true})).unwrap();
    let uses = |s: &mut Session| call(&r, s, "look.palette", json!({})).unwrap().value["yours"].clone();
    assert_eq!(uses(&mut s), json!([{"name":"Moss","colour":"#6d7c49","uses":2}]));
    let before = (hash(&s), shown(&drawn(&s)));

    // Not followed: the palette changes, nothing painted does.
    call(&r, &mut s, "look.keep_colour", json!({"name":"Lichen","colour":"#123456","was":"moss"})).unwrap();
    assert!(!fills(&drawn(&s), [0x12, 0x34, 0x56]) && hash(&s) != before.0);
    assert_eq!(uses(&mut s), json!([{"name":"Lichen","colour":"#123456","uses":0}]));
    call(&r, &mut s, "history.undo", json!({})).unwrap();

    // Followed: the unlocked symbol and the map's sea take it, the locked one keeps the old.
    let out = call(&r, &mut s, "look.keep_colour", json!({"name":"Moss","colour":"#123456","was":"Moss","follow":true})).unwrap();
    assert_eq!(
        (out.value["repainted_ids"].clone(), out.value["locked_kept"].clone(), out.value["map_colours_repainted"].clone()),
        (json!([ids[0]]), json!(1), json!(true))
    );
    assert!(!out.notices.is_empty(), "the lock is said");
    assert_eq!(uses(&mut s), json!([{"name":"Moss","colour":"#123456","uses":1}]));
    assert!(fills(&drawn(&s), [0x12, 0x34, 0x56]), "the sea follows");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!((hash(&s), shown(&drawn(&s))), before, "one undo step");

    for wrong in [
        json!({"name":"moss","colour":"#000000"}),
        json!({"name":"Ash","colour":"#000000","was":"Nothing"}),
        json!({"name":"Ash","colour":"#00000080"}),
        json!({"name":" ","colour":"#000000"}),
        json!({"name":"Ash","colour":"#000000","follow":true}),
    ] {
        assert!(call(&r, &mut s, "look.keep_colour", wrong.clone()).is_err(), "{wrong}");
    }
    // Symbols of a locked fill keep theirs, as a lock on them would keep them; a deleted one
    // (its fill's tombstone) is not counted at all.
    let area = json!([[[-250, -250], [250, -250], [250, -100], [-250, -100]]]);
    let fill =
        call(&r, &mut s, "scatter.fill", json!({"polygon":area,"mix":[{"slot":"terrain.hill"}],"spacing":1,"seed":2})).unwrap().value["fill"].as_u64().unwrap();
    let in_fill = |s: &Session| -> Vec<u64> {
        let map = s.map().unwrap();
        map.objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { area: Some(_), .. })).map(|o| o.id().raw()).collect()
    };
    let filled = in_fill(&s);
    assert!(filled.len() >= 3, "{}", filled.len());
    call(&r, &mut s, "object.restyle", json!({"ids":filled,"role":"ink","colour":"#6d7c49"})).unwrap();
    call(&r, &mut s, "object.delete", json!({"ids":[filled[0]]})).unwrap();
    let painted = |s: &mut Session| uses(s)[0]["uses"].as_u64().unwrap() as usize;
    let standing = filled.len() - 1;
    assert_eq!(painted(&mut s), standing + 2, "the tombstone is not counted; the two mountains are");
    call(&r, &mut s, "object.set_locked", json!({"ids":[fill],"locked":true})).unwrap();
    let out = call(&r, &mut s, "look.keep_colour", json!({"name":"Moss","colour":"#123456","was":"Moss","follow":true})).unwrap();
    assert_eq!((out.value["repainted"].clone(), out.value["locked_kept"].clone()), (json!(1), json!(standing + 1)), "{}", out.value);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    call(&r, &mut s, "look.drop_colour", json!({"name":"MOSS"})).unwrap();
    assert_eq!(uses(&mut s), json!([]));
    assert!(fills(&drawn(&s), [0x6d, 0x7c, 0x49]), "what is painted keeps a removed colour");
}

/// #787 (D251 3a): a colour given to what is placed or sprayed paints each new symbol's main
/// colour (a tree's foliage, a mountain's ground) and its shaded side darker, never its lines, and nothing else changes.
#[test]
fn a_colour_for_what_is_placed_paints_each_symbols_main_colour() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    let own = |s: &Session, id: u64| -> Vec<(String, [u8; 4])> {
        let o = s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap();
        o.content().style.colours.iter().map(|c| (c.role.as_str().to_owned(), c.rgba)).collect()
    };
    let place = |s: &mut Session, slot: &str, colour: Option<&str>| {
        let mut p = json!({"slot":slot,"x":0,"y":120,"seed":3});
        if let Some(c) = colour {
            p["colour"] = json!(c);
        }
        let out = call(&r, s, "symbol.place", p).unwrap();
        assert!(out.notices.iter().all(|n| !n.english().contains("look's")), "{:?}", out.notices);
        s.map().unwrap().objects().iter().map(|o| o.id().raw()).max().unwrap()
    };
    let plain = place(&mut s, "terrain.mountain", None);
    assert!(own(&s, plain).is_empty());
    let mut roles = Vec::new();
    for slot in ["terrain.mountain", "tree.broadleaf"] {
        let id = place(&mut s, slot, Some("#123456"));
        let painted = own(&s, id);
        let of = |role: &str| painted.iter().find(|p| p.0 == role).map(|p| p.1);
        assert_eq!(of("ink"), None, "{slot}: {painted:?}");
        let (main, shade) = if slot == "terrain.mountain" { ("ground", "shade") } else { ("forest", "forest_shade") };
        assert_eq!(of(main), Some([0x12, 0x34, 0x56, 255]), "{slot}: {painted:?}");
        let light = |c: [u8; 4]| c[..3].iter().map(|&v| u32::from(v)).sum::<u32>();
        assert!(of(shade).is_some_and(|c| light(c) < 0x12 + 0x34 + 0x56 && c[3] == 255), "its shaded side is darker: {slot}: {painted:?}");
        roles.push(main.to_owned());
    }
    assert_ne!(roles[0], roles[1], "each symbol's own main colour");

    let mut spray = super::scatter::stroke([10.0, 30.0], [190.0, 150.0], 5);
    spray["colour"] = json!("#654321");
    (spray["spacing"], spray["half_width"]) = (json!(1), json!(60));
    let out = call(&r, &mut s, "scatter.spray", spray.clone()).unwrap();
    let ids: Vec<u64> = out.value["instances"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert!(!ids.is_empty() && out.notices.iter().all(|n| !n.english().contains("keep the look")), "{} {:?}", out.value, out.notices);
    assert!(ids.iter().all(|&id| own(&s, id).contains(&(roles[0].clone(), [0x65, 0x43, 0x21, 255]))), "every sprayed mountain");

    for bad in ["#12345680", "red"] {
        assert!(call(&r, &mut s, "symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0,"colour":bad})).is_err(), "{bad}");
        spray["colour"] = json!(bad);
        assert!(call(&r, &mut s, "scatter.spray", spray.clone()).is_err(), "{bad}");
    }
}

/// A new Battle map, as a host opens it, is drawn in Stone and Timber (R7 B0): the look is current
/// and its pack's props are placed by slot and drawn in its palette's colours (the stone of an altar).
#[test]
fn a_battle_map_is_drawn_in_stone_and_timber_with_its_props() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::Battle).unwrap()).with_packs(packs);
    call(&r, &mut s, "map.new", json!({"kind":"battle"})).unwrap();
    let looks = call(&r, &mut s, "look.list", json!({})).unwrap().value["looks"].as_array().unwrap().clone();
    let current: Vec<&Value> = looks.iter().filter(|l| l["current"] == true).collect();
    assert_eq!(current.len(), 1, "{looks:?}");
    assert_eq!((&current[0]["pack"], &current[0]["look"]), (&json!("battle-stone-and-timber"), &json!("stone-and-timber")), "{looks:?}");
    call(&r, &mut s, "symbol.place", json!({"slot":"prop.altar","x":0,"y":0,"seed":1})).unwrap();
    let after = drawn(&s);
    assert!(art(&after).iter().any(|a| a.starts_with("altar.")), "{:?}", art(&after));
    fn stone(items: &[Item]) -> Vec<Option<Paint>> {
        items
            .iter()
            .flat_map(|i| match i {
                Item::Group { items, .. } => stone(items),
                Item::Instance { paints, .. } => vec![paints.paint(Role::Stone)],
                _ => Vec::new(),
            })
            .collect()
    }
    let palette = fantasymapcraft_tools::packs::battle_stone_and_timber_pack().unwrap();
    let palette = palette.palettes().next().unwrap().paint(Role::Stone).cloned();
    let Some(fantasymapcraft_pack::Paint::Colour(want)) = palette else { panic!("the palette's stone is a colour: {palette:?}") };
    assert_eq!(stone(after.list.items()), [Some(Paint::Solid(want))], "the altar in the palette's stone");
}

/// A Battle pack of a test's own, `crypt`: a look of its own with no palette, and Stone and Timber's first altar.
fn crypt() -> Pack {
    let manifest = "format = 1\nid = \"crypt\"\nversion = 1\nname = \"Crypt\"\nlicence = \"CC0-1.0\"\nmodes = [\"battle\"]\n";
    let look = "id = \"crypt\"\nname = \"Crypt\"\nmode = \"battle\"\n[styles.\"battle.floors\"]\nfill = \"#605850\"\n";
    let files: [(&str, &[u8]); 3] = [
        ("looks/crypt.toml", look.as_bytes()),
        ("pack.toml", manifest.as_bytes()),
        ("symbols/altar.1.toml", include_bytes!("../../../../packs/battle-stone-and-timber/symbols/altar.1.toml")),
    ];
    Pack::load(&files, &PackLimits::default()).unwrap()
}

/// `s` saved, as a file's bytes.
pub(crate) fn saved(s: &mut Session) -> Vec<u8> {
    use fantasymapcraft_base::io::{DirCap, Name, ReplaceTarget};
    let fs = fantasymapcraft_testkit::memfs::MemFs::new();
    let name = Name::new("map.fmap").unwrap();
    let target = ReplaceTarget { dir: Box::new(fs.dir("maps")), name: name.clone() };
    s.save_to(&target, &fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap()).unwrap();
    let mut out = Vec::new();
    fs.dir("maps").open_read(&name).unwrap().read_to_end(&mut out).unwrap();
    out
}

/// A Battle map made before R7 B0 names no look and was drawn in the development look; reopened where hosts load Stone
/// and Timber, it is the same file, map and drawing (review of #879), and so is one that names a look of its own. Only
/// a new map is given Stone and Timber's.
#[test]
fn a_battle_map_made_before_stone_and_timber_is_drawn_as_it_was() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for own in [false, true] {
        // As hosts made it before: the development look, no Battle pack of theirs, a map with no look given.
        let mut s = Session::new().with_look(fantasymapcraft_engine::looks::development(MapKind::Battle).unwrap()).with_packs([crypt()]);
        let old = fantasymapcraft_engine::Registry::with_all_tools().unwrap();
        old.invoke(&mut s, "map.new", json!({"kind":"battle","seed":5}), &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap();
        call(&r, &mut s, "symbol.place", json!({"item":"altar.1","pack":"crypt","x":0,"y":0})).unwrap();
        if own {
            call(&r, &mut s, "look.apply", json!({"pack":"crypt","look":"crypt"})).unwrap();
        }
        let (bytes, was, shown_was) = (saved(&mut s), hash(&s), shown(&drawn(&s)));

        let packs = fantasymapcraft_tools::packs::host_packs().unwrap().into_iter().chain([std::sync::Arc::new(crypt())]);
        let limits = fantasymapcraft_format::BundleLimits::default();
        let mut again = Session::from_bundle(&bytes, Some(host_look(MapKind::Battle).unwrap()), &limits).unwrap().with_packs(packs.clone());
        assert_eq!((hash(&again), shown(&drawn(&again))), (was, shown_was.clone()), "own look: {own}");
        assert_eq!(saved(&mut again), bytes, "own look: {own}");
        // What it would be drawn in, were it given the new map's look: not what it was (so the test sees a change).
        let given =
            Session::from_bundle(&bytes, Some(fantasymapcraft_tools::packs::new_map_look(MapKind::Battle).unwrap()), &limits).unwrap().with_packs(packs);
        assert_eq!(shown(&drawn(&given)) == shown_was, own, "own look: {own}");
    }
    // A new map names Stone and Timber's look, pinned to the pack's version.
    let mut s = Session::new().with_look(host_look(MapKind::Battle).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"battle"})).unwrap();
    let described = call(&r, &mut s, "map.describe", json!({})).unwrap().value;
    assert_eq!(described["look"], json!({"pack":"battle-stone-and-timber","id":"stone-and-timber"}), "{described}");
}

/// `map.describe` names the look that draws the map (#872): on a new town, which names none (its stored
/// `look` null), the host's, the one look.list marks current; once the map names it, the map's own.
#[test]
fn map_describe_names_the_look_that_draws_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = crate::facing::town();
    let own = call(&r, &mut s, "map.describe", json!({})).unwrap().value;
    assert!(own["drawn_look"]["from"] == "map" && !own["look"].is_null(), "a new map names its own: {own}");
    let mut s = super::naming_no_look(&s, s.look().unwrap().clone());
    let described = call(&r, &mut s, "map.describe", json!({})).unwrap().value;
    let listed = call(&r, &mut s, "look.list", json!({})).unwrap().value;
    let current = listed["looks"].as_array().unwrap().iter().find(|l| l["current"] == true).cloned().unwrap();
    let drawn = &described["drawn_look"];
    assert!(described["look"].is_null() && drawn["from"] == "host", "{described}");
    assert_eq!((&drawn["pack"], &drawn["look"]), (&current["pack"], &current["look"]), "{described}");
    call(&r, &mut s, "look.apply", json!({"pack":current["pack"],"look":current["look"]})).unwrap();
    let described = call(&r, &mut s, "map.describe", json!({})).unwrap().value;
    let drawn = &described["drawn_look"];
    assert!(drawn["from"] == "map" && !described["look"].is_null(), "{described}");
}

/// Every text style `look.text_styles` lists is one `label.add` takes, and it lists the City map's names (#872).
#[test]
fn every_text_style_listed_is_one_a_name_may_take() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = crate::facing::town();
    let styles = call(&r, &mut s, "look.text_styles", json!({})).unwrap().value["styles"].as_array().cloned().unwrap();
    assert!(styles.len() > 1, "{styles:?}");
    for style in &styles {
        let added = call(&r, &mut s, "label.add", json!({"text":"Hob's End","style":style["id"],"anchor":{"point":[0, 0]}}));
        assert!(added.is_ok(), "{style}: {:?}", added.err().map(|e| e.message().english()));
    }
}

/// `drawn_look` names the pack and version the map's own look is drawn from, as drawing resolves it, not the
/// first loaded pack with an equal look (review of #875): two versions of a pack with the same look, the older
/// loaded first, and a map that names the newer.
#[test]
fn map_describe_names_the_version_the_look_is_drawn_from_when_two_have_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(vec![winter(1, "#c0d0e0"), winter(2, "#c0d0e0")]);
    let applied = call(&r, &mut s, "look.apply", json!({"pack":"winter","look":"frost"})).unwrap().value;
    assert_eq!(applied["version"], 2, "the newest loaded: {applied}");
    let drawn = call(&r, &mut s, "map.describe", json!({})).unwrap().value["drawn_look"].clone();
    assert_eq!((&drawn["pack"], &drawn["version"], &drawn["from"]), (&json!("winter"), &json!(2), &json!("map")), "{drawn}");
}

/// The colours, however opaque, that fill something on the list for `object`.
fn paints_of(built: &Built, object: u64) -> std::collections::BTreeSet<[u8; 3]> {
    fn fills(items: &[Item], out: &mut std::collections::BTreeSet<[u8; 3]>) {
        for item in items {
            match item {
                Item::Group { items, .. } => fills(items, out),
                Item::Path { paint: Paint::Solid(p), .. } => drop(out.insert([p.0[0], p.0[1], p.0[2]])),
                _ => {}
            }
        }
    }
    fn walk(items: &[Item], id: fantasymapcraft_base::ObjectId, out: &mut std::collections::BTreeSet<[u8; 3]>) {
        for item in items {
            if let Item::Group { object, items, .. } = item {
                if *object == Some(id) { fills(items, out) } else { walk(items, id, out) }
            }
        }
    }
    let mut out = Default::default();
    walk(built.list.items(), fantasymapcraft_base::ObjectId::from_raw(object).unwrap(), &mut out);
    out
}

/// D272: a road and a river take colours of their own by the roles they are painted in, over their bridges and fords too,
/// and leave every other line as it was; the look's come back with a reset. A role a line has not is refused with those it
/// has, and so is a colour that is not opaque.
#[test]
fn a_road_and_a_river_are_drawn_in_their_own_colours() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    let line = |s: &mut Session, name: &str, params: Value| call(&r, s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap();
    let wide = json!({"amplitude":0,"wavelength":40,"mouth_width":30,"taper":0,"jaggedness":0});
    let river = line(&mut s, "river.draw", json!({"steps":[[-200,0],[200,0]],"preset":wide}));
    let road = line(&mut s, "route.draw", json!({"class":"road","steps":[[0,-150],[0,150]]}));
    let trail = line(&mut s, "route.draw", json!({"class":"trail","steps":[[100,-150],[100,-60]]}));
    let before = drawn(&s);
    let (black, white) = ([0, 0, 0], [255, 255, 255]);
    for (id, role, colour) in [(road, "ink", "#000000"), (road, "paper", "#ffffff"), (river, "sea", "#ffffff"), (river, "water_ink", "#000000")] {
        call(&r, &mut s, "object.restyle", json!({"ids":[id],"role":role,"colour":colour})).unwrap();
    }
    let after = drawn(&s);
    for id in [road, river] {
        assert_ne!(paints_of(&before, id), [black, white].into());
        assert_eq!(paints_of(&after, id), [black, white].into(), "{id}");
    }
    assert_eq!(paints_of(&after, trail), paints_of(&before, trail));

    // A trail's surface is its bridges' decks alone.
    let sea = line(&mut s, "route.draw", json!({"class":"sea_route","steps":[[100,60],[100,150]]}));
    call(&r, &mut s, "object.restyle", json!({"ids":[trail],"role":"paper","colour":"#a0b0c0"})).unwrap();
    call(&r, &mut s, "route.edit", json!({"id":trail,"steps":[{"move":{"index":1,"x":100,"y":50}}]})).unwrap();
    assert!(paints_of(&drawn(&s), trail).contains(&[0xa0, 0xb0, 0xc0]));
    for (id, role, has) in [(road, "sea", "paper, ink"), (sea, "paper", "ink"), (river, "ink", "sea, water_ink")] {
        let e = call(&r, &mut s, "object.restyle", json!({"ids":[id],"role":role,"colour":"#102030"})).unwrap_err();
        assert!(format!("{e:?}").contains(has), "{role}: {e:?}");
    }
    call(&r, &mut s, "object.restyle", json!({"ids":[road],"role":"ink","colour":"#10203080"})).unwrap_err();

    call(&r, &mut s, "object.restyle", json!({"ids":[road, river, trail],"reset":true})).unwrap();
    let after = drawn(&s);
    for id in [road, river] {
        assert_eq!(paints_of(&after, id), paints_of(&before, id));
    }
}

/// D272: a road and a river drawn in colours of their own look as ones recoloured afterwards do, in one step; a solid line is a
/// casing alone. Objects without a role are left alone, and named, when others have it.
#[test]
fn lines_are_drawn_in_colours_of_their_own_in_one_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    let empty = s.map().unwrap().semantic_hash();
    let road = json!({"class":"road","steps":[[0,-150],[0,150]]});
    let river = json!({"steps":[[-200,0],[200,0]],"seed":4});
    let with = |params: &Value, colours: Value| {
        let mut p = params.clone();
        p["colours"] = colours;
        p
    };
    let id = |o: &Outcome| o.value["ids"]["object"].as_u64().unwrap();
    for (name, params, role, other) in [("route.draw", &road, "ink", "sea"), ("river.draw", &river, "sea", "ink")] {
        let own = id(&call(&r, &mut s, name, with(params, json!({role: "#c01020"}))).unwrap());
        assert!(paints_of(&drawn(&s), own).contains(&[0xc0, 0x10, 0x20]), "{name}");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(s.map().unwrap().semantic_hash(), empty, "{name}");
        for (colours, says) in [(json!({other: "#c01020"}), "colour roles are"), (json!({role: "#c0102080"}), "opaque"), (json!({"no": "#c01020"}), "roles")] {
            let e = call(&r, &mut s, name, with(params, colours)).unwrap_err();
            assert!(e.message().english().contains(says), "{e:?}");
        }
        assert_eq!(s.map().unwrap().semantic_hash(), empty, "{name}");
    }
    let solid = with(&road, json!({"ink":"#c01020"}));
    let solid = |dash: Value| {
        let mut p = solid.clone();
        p["style"] = json!({"casing":4,"fill":0,"dash":dash});
        p
    };
    let line = id(&call(&r, &mut s, "route.draw", solid(Value::Null)).unwrap());
    assert_eq!(paints_of(&drawn(&s), line), [[0xc0, 0x10, 0x20]].into());
    let e = call(&r, &mut s, "route.draw", solid(json!({"width":4,"on":10,"off":0}))).unwrap_err();
    assert!(e.message().english().contains("solid line"), "{e:?}");

    let river = id(&call(&r, &mut s, "river.draw", river).unwrap());
    let out = call(&r, &mut s, "object.restyle", json!({"ids":[river, line],"role":"ink","colour":"#203040"})).unwrap();
    assert_eq!((&out.value["restyled"], &out.value["without"]), (&json!([line]), &json!([river])));
    assert!(out.notices.iter().any(|n| n.english().contains("left as it is")), "{:?}", out.notices);

    // A see-through colour is a tree's to take; the river, which has none of it, is left alone.
    let tree = id(&call(&r, &mut s, "symbol.place", json!({"slot":"tree.broadleaf","x":40,"y":40})).unwrap());
    let see_through = |ids: Value, role: &str| json!({"ids":ids,"role":role,"colour":"#20304080"});
    let out = call(&r, &mut s, "object.restyle", see_through(json!([river, tree]), "forest")).unwrap();
    assert_eq!((&out.value["restyled"], &out.value["without"]), (&json!([tree]), &json!([river])));
    assert!(call(&r, &mut s, "object.restyle", see_through(json!([line, tree]), "ink")).is_err());
}

/// A look's shade that is a wash over the ground may be given another see-through colour; what is drawn solid may not.
#[test]
fn a_shade_may_be_see_through() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    call(&r, &mut s, "look.recolour", json!({"role":"shade","colour":"#6e71774d"})).unwrap();
    let shown = call(&r, &mut s, "look.colours", json!({})).unwrap().value.to_string();
    assert!(shown.contains("#6e71774d"), "{shown}");
    assert!(call(&r, &mut s, "look.recolour", json!({"role":"ground","colour":"#6e71774d"})).is_err());
}

/// D272: an outline makes a lake, water lying on the land in a colour of its own, which the sea beside it and a second lake do
/// not take; a river that ends in it runs into it. What suits only land's coast is refused.
#[test]
fn an_outline_makes_a_lake_in_a_colour_of_its_own() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]})).unwrap();
    let before = s.map().unwrap().semantic_hash();
    let round = |x: f64| json!([[x - 50.0, 0], [x, -40], [x + 50.0, 0], [x, 40]]);
    let grey = [0x99, 0xa0, 0x96];
    let ask = json!({"sketch":round(-120.0),"band":6,"seed":3,"lake":true,"colours":{"sea":"#99a096"}});
    let preview = json!({"sketch":round(-120.0),"band":6,"seed":3,"lake":true});
    let shown = call(&r, &mut s, "land.outline_preview", preview).unwrap().value;
    let made = call(&r, &mut s, "land.outline", ask.clone()).unwrap().value;
    assert_eq!(shown["land"], made["land"]);
    let lake = made["object"].as_u64().unwrap();
    let id = fantasymapcraft_base::ObjectId::from_raw(lake).unwrap();
    assert!(s.map().unwrap().layer(CoreKind::WorldWater).unwrap().nodes.iter().any(|n| n.objects().contains(&id)));
    let other = call(&r, &mut s, "land.outline", json!({"sketch":round(120.0),"lake":true})).unwrap().value["object"].as_u64().unwrap();
    let built = drawn(&s);
    assert_eq!(paints_of(&built, lake), [grey].into());
    let sea = paints_of(&built, other);
    assert!(sea.len() == 1 && sea != [grey].into(), "{sea:?}");
    let river = call(&r, &mut s, "river.draw", json!({"steps":[[-120,0],[-120,200]]})).unwrap().value;
    assert_eq!(river["ends"][0]["joins"].as_u64(), Some(lake), "{river}");

    call(&r, &mut s, "object.restyle", json!({"ids":[lake],"reset":true})).unwrap();
    assert_eq!(paints_of(&drawn(&s), lake), sea);
    for _ in 0..4 {
        call(&r, &mut s, "history.undo", json!({})).unwrap();
    }
    assert_eq!(s.map().unwrap().semantic_hash(), before);
    for (name, value) in
        [("inlets", json!(2)), ("mouths", json!([[-120, 40]])), ("into", json!(1)), ("shores", json!({"beach":{"id":"land-rocky","version":1}}))]
    {
        let mut p = ask.clone();
        p[name] = value;
        assert!(call(&r, &mut s, "land.outline", p).is_err(), "{name}");
    }
    assert!(call(&r, &mut s, "land.outline", json!({"sketch":round(0.0),"colours":{"sea":"#99a096"}})).is_err());
}

/// Another look draws a fill in its own drawings and keeps the colours of its mix and of what was coloured by hand; what the mix
/// gives no colours to takes the new look's.
#[test]
fn another_look_keeps_a_mixs_colours_and_those_by_hand() {
    use fantasymapcraft_doc::Payload;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    call(&r, &mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]})).unwrap();
    let mix = json!([{"slot":"tree.broadleaf","colours":{"forest":"#d8cfa0"}}, {"slot":"tree.conifer"}]);
    let area = json!([[[-200, -200], [200, -200], [200, 200], [-200, 200]]]);
    let fill = call(&r, &mut s, "scatter.fill", json!({"polygon":area,"mix":mix,"spacing":1,"seed":3})).unwrap().value["fill"].clone();
    let trees = |s: &Session| -> Vec<(u64, Vec<[u8; 4]>)> {
        let of = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Instance { .. });
        s.map().unwrap().objects().iter().filter(|o| of(o)).map(|o| (o.id().raw(), o.content().style.colours.iter().map(|c| c.rgba).collect())).collect()
    };
    let plain = trees(&s).iter().find(|t| t.1.is_empty()).unwrap().0;
    call(&r, &mut s, "object.restyle", json!({"ids":[plain],"role":"forest","colour":"#102030"})).unwrap();
    let before = (trees(&s), drawn(&s));
    call(&r, &mut s, "look.apply", json!({"pack":"world-pencil","look":"graphite"})).unwrap();
    assert_eq!(trees(&s), before.0);
    let now = drawn(&s);
    assert_ne!(shown(&now), shown(&before.1));
    let uses = |built: &Built, rgb: [u8; 3]| format!("{:?}", built.list.items()).contains(&format!("{}, {}, {}, 255", rgb[0], rgb[1], rgb[2]));
    for rgb in [[0xd8, 0xcf, 0xa0], [0x10, 0x20, 0x30]] {
        assert!(uses(&before.1, rgb) && uses(&now, rgb), "{rgb:?}");
    }
    call(&r, &mut s, "scatter.rederive", json!({"fill":fill})).unwrap();
    let after = trees(&s);
    assert!(after.iter().any(|t| t.1 == [[0xd8, 0xcf, 0xa0, 255]]) && after.iter().any(|t| t.0 == plain && t.1 == [[0x10, 0x20, 0x30, 255]]));
}

/// A look can be chosen from the list alone: each of our own says what its drawings are like, and each what its names are lettered
/// in, as the text styles say too.
#[test]
fn a_look_listed_says_what_its_drawings_and_lettering_are_like() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    for kind in ["world", "city", "battle"] {
        let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(packs.clone());
        call(&r, &mut s, "map.new", json!({"kind":kind})).unwrap();
        let looks = call(&r, &mut s, "look.list", json!({})).unwrap().value["looks"].as_array().cloned().unwrap();
        assert!(!looks.is_empty());
        for look in &looks {
            assert!(look["drawings"].is_string() && look["lettering"]["font"].is_string(), "{look}");
        }
        if kind == "world" {
            let capitals = |id: &str| looks.iter().find(|l| l["look"] == id).unwrap()["lettering"]["capitals"].clone();
            assert_eq!((capitals("parchment"), capitals("graphite")), (json!(false), json!(true)));
            call(&r, &mut s, "look.apply", json!({"pack":"world-pencil","look":"graphite"})).unwrap();
            let styles = call(&r, &mut s, "look.text_styles", json!({})).unwrap().value["styles"].as_array().cloned().unwrap();
            let plain = styles.iter().find(|s| s["id"] == "names.default").unwrap();
            let listed = &looks.iter().find(|l| l["look"] == "graphite").unwrap()["lettering"];
            assert_eq!((&plain["font"], &plain["capitals"]), (&listed["font"], &listed["capitals"]), "the look's own style first");
        }
    }
}

/// A mountain placed in a kept colour follows that colour whole: its shaded side is what placing it in the new one gives, while one
/// whose shaded side was coloured apart keeps that.
#[test]
fn a_mountains_shaded_side_follows_the_kept_colour_it_was_made_from() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    let place = |s: &mut Session, colour: &str| {
        call(&r, s, "symbol.place", json!({"slot":"terrain.mountain","x":0,"y":120,"seed":3,"colour":colour})).unwrap();
        s.map().unwrap().objects().iter().map(|o| o.id()).max().unwrap()
    };
    let own = |s: &Session, id| s.map().unwrap().object(id).unwrap().content().style.clone();
    call(&r, &mut s, "look.keep_colour", json!({"name":"Moss","colour":"#6d7c49"})).unwrap();
    let (whole, apart) = (place(&mut s, "#6d7c49"), place(&mut s, "#6d7c49"));
    call(&r, &mut s, "object.restyle", json!({"ids":[apart.raw()],"role":"shade","colour":"#112233"})).unwrap();
    call(&r, &mut s, "look.keep_colour", json!({"name":"Moss","colour":"#a04030","was":"Moss","follow":true})).unwrap();
    let placed = place(&mut s, "#a04030");
    assert_eq!(own(&s, whole), own(&s, placed));
    let shade = |id| own(&s, id).colours.iter().find(|c| c.role.as_str() == "shade").map(|c| c.rgba);
    assert_eq!(shade(apart), Some([0x11, 0x22, 0x33, 255]));
}

/// In a fill whose mix gives its mountains a kept colour, ground and shaded side, both follow that colour, in the mix and on every
/// mountain of it alike, so none is taken for one coloured by hand and a later deal of the fill changes nothing.
#[test]
fn a_mixs_mountains_follow_a_kept_colour_with_their_shaded_sides() {
    use fantasymapcraft_doc::Payload;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    let place = |s: &mut Session, colour: &str| {
        call(&r, s, "symbol.place", json!({"slot":"terrain.mountain","x":0,"y":-700,"seed":3,"colour":colour})).unwrap();
        let id = s.map().unwrap().objects().iter().map(|o| o.id()).max().unwrap();
        s.map().unwrap().object(id).unwrap().content().style.clone()
    };
    call(&r, &mut s, "look.keep_colour", json!({"name":"Moss","colour":"#6d7c49"})).unwrap();
    let given = place(&mut s, "#6d7c49");
    assert!(given.colours.len() > 1, "its ground and its shaded side: {given:?}");
    let hex = |c: [u8; 4]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let colours: serde_json::Map<_, _> = given.colours.iter().map(|c| (c.role.as_str().to_owned(), json!(hex(c.rgba)))).collect();
    let area = crate::scatter::rect(-300.0, -300.0, 300.0, 300.0);
    let fill = call(&r, &mut s, "scatter.fill", json!({"polygon":[area],"mix":[{"slot":"terrain.mountain","weight":1,"colours":colours}],"seed":5})).unwrap();
    call(&r, &mut s, "look.keep_colour", json!({"name":"Moss","colour":"#a04030","was":"Moss","follow":true})).unwrap();
    let now = place(&mut s, "#a04030");
    assert_ne!(now, given);
    let map = s.map().unwrap();
    let mixes: Vec<_> = map.objects().iter().filter_map(|o| if let Payload::FillArea(f) = o.payload() { Some(f.mix[0].style.clone()) } else { None }).collect();
    assert_eq!(mixes, std::slice::from_ref(&now));
    let worn: Vec<_> =
        map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { area: Some(_), .. })).map(|o| o.content().style.clone()).collect();
    assert!(worn.len() > 3 && worn.iter().all(|w| *w == now), "{} mountains", worn.len());
    let before = map.semantic_hash();
    let id = fill.value["fill"].as_u64().or_else(|| fill.value["id"].as_u64()).unwrap();
    call(&r, &mut s, "scatter.rederive", json!({ "fill": id })).unwrap();
    assert_eq!(s.map().unwrap().semantic_hash(), before);
}

/// A colour for a symbol's main part takes its shaded side along when that is asked for, as placing it in the colour does: in
/// `object.restyle`, there and back, and by `colour` of a mix's symbol. A shade given a colour by itself stays, and `colours` and
/// a plain restyle paint the one role they name.
#[test]
fn a_shaded_side_follows_its_main_colour_unless_it_was_given_one() {
    use fantasymapcraft_doc::{Payload, StyleOverrides};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world(Vec::new());
    let place = |s: &mut Session, colour: Option<&str>| {
        call(&r, s, "symbol.place", json!({"slot":"tree.broadleaf","x":0,"y":120,"seed":3,"colour":colour})).unwrap();
        s.map().unwrap().objects().iter().map(|o| o.id()).max().unwrap()
    };
    let own = |s: &Session, id| s.map().unwrap().object(id).unwrap().content().style.clone();
    let restyle = |s: &mut Session, id: fantasymapcraft_base::ObjectId, role: &str, colour: Option<&str>, with_shade: bool| {
        let mut ask = json!({"ids":[id.raw()],"role":role,"with_shade":with_shade});
        if let Some(c) = colour {
            ask["colour"] = json!(c);
        } else {
            ask["reset"] = json!(true);
        }
        call(&r, s, "object.restyle", ask).unwrap();
    };
    let (rust, moss) = (place(&mut s, Some("#b46b40")), place(&mut s, Some("#6d7c49")));
    let (rust, moss) = (own(&s, rust), own(&s, moss));
    assert!(rust.colours.len() == 2 && moss.colours.len() == 2, "leaves and their shade: {rust:?}");
    let tree = place(&mut s, None);
    restyle(&mut s, tree, "forest", Some("#b46b40"), true);
    assert_eq!(own(&s, tree), rust);
    restyle(&mut s, tree, "forest", Some("#6d7c49"), true);
    assert_eq!(own(&s, tree), moss);
    restyle(&mut s, tree, "forest", None, true);
    assert_eq!(own(&s, tree), StyleOverrides::default());
    restyle(&mut s, tree, "forest", Some("#b46b40"), false);
    assert_eq!(own(&s, tree).colours.len(), 1, "the one role");
    // By hand.
    restyle(&mut s, tree, "forest_shade", Some("#112233"), true);
    restyle(&mut s, tree, "forest", Some("#6d7c49"), true);
    let shade = |style: &StyleOverrides| style.colours.iter().find(|c| c.role.as_str() == "forest_shade").map(|c| c.rgba);
    assert_eq!(shade(&own(&s, tree)), Some([0x11, 0x22, 0x33, 255]));
    restyle(&mut s, tree, "forest", None, true);
    assert_eq!(shade(&own(&s, tree)), Some([0x11, 0x22, 0x33, 255]));

    let mut mixed = |item: serde_json::Value| {
        let area = crate::scatter::rect(-300.0, -300.0, 300.0, 300.0);
        let fill = call(&r, &mut s, "scatter.fill", json!({"polygon":[area],"mix":[item],"seed":5})).unwrap().value["fill"].as_u64().unwrap();
        let Some(Payload::FillArea(f)) = s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(fill).unwrap()).map(|o| o.payload().clone()) else {
            panic!("a fill")
        };
        f.mix[0].style.clone()
    };
    assert_eq!(mixed(json!({"slot":"tree.broadleaf","colour":"#b46b40"})), rust);
    assert_eq!(shade(&mixed(json!({"slot":"tree.broadleaf","colour":"#b46b40","colours":{"forest_shade":"#112233"}}))), Some([0x11, 0x22, 0x33, 255]));
    assert_eq!(mixed(json!({"slot":"tree.broadleaf","colours":{"forest":"#b46b40"}})).colours.len(), 1);
}
