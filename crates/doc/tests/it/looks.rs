//! The map's look by group, its overrides and an object's style overrides (R4 K1): content,
//! round-tripped, refused out of range, and additive to maps from before them.

use std::collections::BTreeSet;

use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, DocError, LoadedMap, LookGroup, LookOverrides, Map, MapLook, ObjectContent, PackItemRef, PackRef, RoleColour, StyleOverrides,
};
use serde_json::{Value, json};

use crate::{pack_ref, pinned, ref_id, world};

fn item(pack: &str, look: &str) -> PackItemRef {
    PackItemRef { pack: ref_id(pack), id: ref_id(look) }
}

fn colour(role: &str, rgba: [u8; 4]) -> RoleColour {
    RoleColour { role: ref_id(role), rgba }
}

fn other_pack() -> PackRef {
    PackRef { id: ref_id("parchment-kit"), version: 1, content_hash: [8; 32], name: None }
}

fn packs() -> Vec<PackRef> {
    vec![pack_ref(), other_pack()]
}

/// Colours from another pack's look, everything else from `dev-world`'s inked look, with map
/// overrides.
fn partial() -> MapLook {
    let look = MapLook::uniform(item("dev-world", "inked")).with_group(LookGroup::Colours, Some(item("parchment-kit", "sepia")));
    MapLook {
        overrides: LookOverrides {
            colours: vec![colour("ink", [20, 10, 5, 255]), colour("sea", [90, 120, 150, 255])],
            grid_opacity: Some(40),
            outlines: Vec::new(),
        },
        ..look
    }
}

/// A styled symbol: its ink role recoloured.
fn styled() -> ObjectContent {
    ObjectContent { style: StyleOverrides { colours: vec![colour("ink", [200, 30, 30, 255])] }, ..pinned(4096) }
}

/// `world`'s map with the partial look and the styled symbol.
pub fn looked(bk: &mut Bookkeeping) -> (Map, fantasymapcraft_base::ObjectId) {
    let map = world(bk).with_look(partial(), packs()).unwrap();
    let (map, symbol) = map.with_new_object(CoreKind::WorldPlaces, None, styled(), bk).unwrap();
    (map, symbol)
}

fn read(bytes: &[u8]) -> Result<Map, serde_json::Error> {
    serde_json::from_slice::<LoadedMap>(bytes).map(|l| l.into_map(&mut Bookkeeping::default()).unwrap())
}

fn digest(bytes: &[u8]) -> String {
    fantasymapcraft_base::blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A map from before K1 that names one look reads as that look in every group, and writes back to
/// its bytes with its hash (both recorded before K1).
#[test]
fn maps_from_before_map_looks_keep_their_bytes_hash_and_look() {
    let mut bk = Bookkeeping::default();
    let one = item("dev-world", "inked");
    let map = world(&mut bk).with_look(MapLook::uniform(one.clone()), vec![pack_ref()]).unwrap();
    let bytes = serde_json::to_vec(&map).unwrap();
    assert_eq!(digest(&crate::as_before(&bytes)), "d0e131af6fd88a0bf7c2cf2dc3f27c7e3753da57f3ae1975e528db2bc49cab03");
    assert_eq!(map.semantic_hash().to_string(), "96dec38c78b756a4bfc06f88bf16faf3b9b352bdec7e61b385cc8d6c84bc2002");
    let again = read(&bytes).unwrap();
    assert!(LookGroup::ALL.iter().all(|&g| again.look().group(g) == Some(&one)), "every group is the one look");
    assert_eq!(again.look().single(), Some(&one));
    assert_eq!(serde_json::to_vec(&again).unwrap(), bytes);
    assert_eq!(again.semantic_hash(), map.semantic_hash());
}

/// Before K1 a map's one look was an opaque reference whose pack it need not list. A map written
/// so by the code before K1 (`tests/it/fixtures/legacy-look-unlisted-pack.json`: `world`'s map
/// naming `unlisted-kit`'s sepia, listing only `dev-world`; written by this crate at 1dc7a978,
/// its hash recorded then) loads with that look in every group, its hash and its bytes; that look
/// can still be set by an edit, while a look of any other form naming the same pack is refused.
#[test]
fn a_single_look_from_before_k1_naming_an_unlisted_pack_still_loads() {
    let bytes = include_bytes!("fixtures/legacy-look-unlisted-pack.json");
    // Without the grain every map had in its settings then, which `format` steps over in such a file.
    let mut without: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    assert!(without["settings"].as_object_mut().unwrap().remove("tooth").is_some());
    let map = read(&serde_json::to_vec(&without).unwrap()).unwrap();
    assert_eq!(map.semantic_hash().to_string(), "d2d206fcd626719c8088e51a66142d406e55056794af89a798958bac400efd64");
    let one = item("unlisted-kit", "sepia");
    assert_eq!(map.look().single(), Some(&one));
    assert!(map.packs().iter().all(|p| p.id != one.pack), "its pack is not listed");
    assert_eq!(crate::as_before(&serde_json::to_vec(&map).unwrap()), bytes, "it writes back to its bytes");

    let plain = world(&mut Bookkeeping::default());
    let again = plain.with_look(MapLook::uniform(one.clone()), vec![pack_ref()]).unwrap();
    assert_eq!(again.semantic_hash(), map.semantic_hash(), "the edit before K1 makes the same map");
    let colours = MapLook::default().with_group(LookGroup::Colours, Some(one.clone()));
    let overridden = MapLook { overrides: LookOverrides { grid_opacity: Some(10), ..Default::default() }, ..MapLook::uniform(one) };
    for other in [colours, overridden] {
        assert!(matches!(plain.with_look(other.clone(), vec![pack_ref()]), Err(DocError::LookPack { .. })), "{other:?}");
    }
}

/// One look may be named without `text` or `symbols`, which its pack has not: it is the map's one look still, in the one form that
/// says so, its pack listed. Without another group, or with another look in one, it is not one look.
#[test]
fn one_look_may_be_named_without_text_or_symbols_of_its_own() {
    let one = item("dev-world", "inked");
    let map = world(&mut Bookkeeping::default());
    for g in LookGroup::ALL {
        let look = MapLook::uniform(one.clone()).with_group(g, None);
        let may = matches!(g, LookGroup::Text | LookGroup::Symbols);
        assert_eq!((look.uniform_look(), look.single()), (may.then_some(&one), None), "{g:?}");
        assert!(matches!(map.with_look(look.clone(), Vec::new()), Err(DocError::LookPack { .. })), "{g:?}");
        let written = serde_json::to_value(map.with_look(look, vec![pack_ref()]).unwrap()).unwrap();
        assert!(written.get("look").is_none() && written["map_look"].as_object().unwrap().len() == 5, "{g:?}: {written}");
    }
    assert_eq!(MapLook::uniform(one).with_group(LookGroup::Symbols, Some(item("parchment-kit", "sepia"))).uniform_look(), None);
}

/// The colour helpers keep a list in role order with each role once, replace a role's colour, take
/// one out, and refuse the colour past the cap.
#[test]
fn colour_helpers_keep_roles_sorted_unique_and_within_the_cap() {
    let s = StyleOverrides::default().with_colour(ref_id("sea"), [1; 4]).unwrap().with_colour(ref_id("ink"), [2; 4]).unwrap();
    let s = s.with_colour(ref_id("sea"), [3; 4]).unwrap();
    assert!(s.validate().is_ok());
    assert_eq!(s.colours.iter().map(|c| (c.role.as_str(), c.rgba)).collect::<Vec<_>>(), [("ink", [2; 4]), ("sea", [3; 4])]);
    assert!(s.without_colour(&ref_id("ink")).colours.iter().all(|c| c.role.as_str() != "ink"));
    let mut full = LookOverrides::default();
    for i in 0..fantasymapcraft_doc::look::MAX_ROLE_COLOURS {
        full = full.with_colour(ref_id(&format!("role{i:03}")), [0; 4]).unwrap();
    }
    assert!(full.with_colour(ref_id("one-more"), [0; 4]).is_err(), "past the cap");
    assert!(full.with_colour(ref_id("role000"), [9; 4]).is_ok(), "replacing at the cap");
}

/// A partial look (colours from another look, with map overrides) and a symbol's style overrides
/// survive writing and reading whole; the symbol's overrides survive a change of the map's look,
/// and the partial look is not the look of any one group.
#[test]
fn a_partial_look_and_style_overrides_survive_reopening_and_a_look_change() {
    let mut bk = Bookkeeping::default();
    let (map, symbol) = looked(&mut bk);
    let again = read(&serde_json::to_vec(&map).unwrap()).unwrap();
    assert_eq!(again.look(), map.look());
    assert_eq!(again.object(symbol).unwrap().content(), map.object(symbol).unwrap().content());
    assert_eq!(again.semantic_hash(), map.semantic_hash());
    assert_ne!(again.look().group(LookGroup::Colours), again.look().group(LookGroup::Symbols), "colours kept apart from the rest");
    assert_eq!(again.look().uniform_look(), None);

    let switched = map.with_look(MapLook::uniform(item("parchment-kit", "sepia")), packs()).unwrap();
    assert_eq!(switched.object(symbol).unwrap().content().style, styled().style, "the symbol keeps its overrides");
    let reopened = read(&serde_json::to_vec(&switched).unwrap()).unwrap();
    assert_eq!(reopened.object(symbol).unwrap().content().style, styled().style);
}

/// Every group, every override and an object's style overrides are content: each change gives a
/// hash of its own, and a look of one group differs from the same look in another group.
#[test]
fn every_group_and_override_changes_the_hash() {
    let mut bk = Bookkeeping::default();
    let (map, symbol) = looked(&mut bk);
    let look = partial();
    let with = |l: MapLook| map.with_look(l, packs()).unwrap();
    let mut edits: Vec<(String, Map)> = LookGroup::ALL
        .iter()
        .flat_map(|&g| {
            [
                (format!("{g:?} to default"), with(look.with_group(g, None))),
                (format!("{g:?} to another look"), with(look.with_group(g, Some(item("dev-world", "plain"))))),
            ]
        })
        .collect();
    let overrides = |o: LookOverrides| with(MapLook { overrides: o, ..look.clone() });
    edits.push(("no map colours".into(), overrides(LookOverrides { colours: Vec::new(), ..look.overrides.clone() })));
    edits.push(("another map colour".into(), overrides(LookOverrides { colours: vec![colour("ink", [20, 10, 6, 255])], ..look.overrides.clone() })));
    edits.push(("no grid opacity".into(), overrides(LookOverrides { grid_opacity: None, ..look.overrides.clone() })));
    let outlined = |style: &str, width| LookOverrides {
        outlines: vec![fantasymapcraft_doc::StyleOutline { style: fantasymapcraft_doc::RefId::new(style).unwrap(), width: Some(width), colour: None }],
        ..look.overrides.clone()
    };
    edits.push(("the outline of names in a style".into(), overrides(outlined("names.water", 40))));
    edits.push(("another width".into(), overrides(outlined("names.water", 0))));
    edits.push(("another style".into(), overrides(outlined("names.default", 40))));
    let coloured = |width, rgba| look.overrides.with_outline(&fantasymapcraft_doc::RefId::new("names.water").unwrap(), width, Some(rgba)).unwrap();
    edits.push(("the outline's colour".into(), overrides(coloured(None, [1, 2, 3, 255]))));
    edits.push(("another colour".into(), overrides(coloured(None, [1, 2, 4, 255]))));
    edits.push(("a colour and a width".into(), overrides(coloured(Some(40), [1, 2, 3, 255]))));
    edits.push(("a colour and no width".into(), overrides(coloured(Some(0), [1, 2, 3, 255]))));
    edits.push(("grid opacity".into(), overrides(LookOverrides { grid_opacity: Some(41), ..look.overrides.clone() })));
    edits.push(("no look".into(), with(MapLook::default())));
    edits.push(("one look".into(), with(MapLook::uniform(item("dev-world", "inked")))));
    for group in [LookGroup::Text, LookGroup::Symbols] {
        edits.push((format!("one look without {group:?} of its own"), with(MapLook::uniform(item("dev-world", "inked")).with_group(group, None))));
    }
    edits.push((
        "one look, its grid overridden".into(),
        with(MapLook { overrides: LookOverrides { grid_opacity: Some(40), ..Default::default() }, ..MapLook::uniform(item("dev-world", "inked")) }),
    ));
    let restyle =
        |s: StyleOverrides| map.with_object(symbol, ObjectContent { style: s, ..map.object(symbol).unwrap().content().clone() }, &mut bk.clone()).unwrap();
    edits.push(("no style".into(), restyle(StyleOverrides::default())));
    edits.push(("another style".into(), restyle(StyleOverrides { colours: vec![colour("ink", [200, 30, 31, 255])] })));
    edits.push(("a style of another role".into(), restyle(StyleOverrides { colours: vec![colour("shade", [200, 30, 30, 255])] })));
    let mut seen = BTreeSet::from([map.semantic_hash()]);
    for (what, edited) in &edits {
        assert!(seen.insert(edited.semantic_hash()), "{what} left the hash, or matched another edit's");
        let back = read(&serde_json::to_vec(edited).unwrap()).unwrap();
        assert_eq!(back.semantic_hash(), edited.semantic_hash(), "{what} round-trips");
    }
}

/// A look naming a pack the map does not list, overrides out of order, repeated, too many or out of
/// range, and a look written in two forms or in the wrong one are refused, by the edits and on
/// reading.
#[test]
fn looks_and_styles_out_of_range_are_refused_on_every_route() {
    let mut bk = Bookkeeping::default();
    let (map, symbol) = looked(&mut bk);
    assert!(map.with_look(partial(), vec![pack_ref()]).is_err(), "the colours' pack is not listed");
    let unsorted = LookOverrides { colours: vec![colour("sea", [0; 4]), colour("ink", [0; 4])], grid_opacity: None, outlines: Vec::new() };
    let twice = LookOverrides { colours: vec![colour("ink", [0; 4]), colour("ink", [1; 4])], grid_opacity: None, outlines: Vec::new() };
    let opaque = LookOverrides { colours: Vec::new(), grid_opacity: Some(101), outlines: Vec::new() };
    for bad in [unsorted.clone(), twice.clone(), opaque] {
        assert!(map.with_look(MapLook { overrides: bad.clone(), ..partial() }, packs()).is_err(), "{bad:?}");
    }
    for bad in [unsorted.colours, twice.colours] {
        let content = ObjectContent { style: StyleOverrides { colours: bad.clone() }, ..pinned(0) };
        assert!(map.with_object(symbol, content, &mut bk.clone()).is_err(), "{bad:?}");
    }

    let good: Value = serde_json::to_value(&map).unwrap();
    assert!(read(&serde_json::to_vec(&good).unwrap()).is_ok());
    let symbol_at = good["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(symbol.raw())).unwrap();
    let refused = |what: &str, edit: &dyn Fn(&mut Value)| {
        let mut v = good.clone();
        edit(&mut v);
        assert!(read(&serde_json::to_vec(&v).unwrap()).is_err(), "{what} was accepted");
    };
    refused("an unlisted pack", &|v| v["packs"] = json!([serde_json::to_value(pack_ref()).unwrap()]));
    refused("two forms", &|v| v["look"] = json!({ "pack": "dev-world", "id": "inked" }));
    refused("the old form written new", &|v| v["map_look"] = serde_json::to_value(MapLook::uniform(item("dev-world", "inked"))).unwrap());
    refused("the default written", &|v| v["map_look"] = json!({}));
    refused("map colours out of order", &|v| {
        v["map_look"]["overrides"]["colours"] = json!([{ "role": "sea", "rgba": [0, 0, 0, 0] }, { "role": "ink", "rgba": [0, 0, 0, 0] }])
    });
    refused("an outline of nothing", &|v| v["map_look"]["overrides"]["outlines"] = json!([{ "style": "names.water" }]));
    refused("grid opacity past 100", &|v| v["map_look"]["overrides"]["grid_opacity"] = json!(101));
    refused("an unknown group", &|v| v["map_look"]["water"] = json!({ "pack": "dev-world", "id": "inked" }));
    let many: Vec<Value> = (0..65).map(|i| json!({ "role": format!("role{i:02}"), "rgba": [0, 0, 0, 255] })).collect();
    refused("too many style colours", &|v| v["objects"][symbol_at]["content"]["style"]["colours"] = json!(many));
    refused("style colours repeated", &|v| {
        v["objects"][symbol_at]["content"]["style"]["colours"] = json!([{ "role": "ink", "rgba": [0, 0, 0, 0] }, { "role": "ink", "rgba": [0, 0, 0, 0] }])
    });
    refused("a colour of three channels", &|v| v["objects"][symbol_at]["content"]["style"]["colours"] = json!([{ "role": "ink", "rgba": [0, 0, 0] }]));
}
