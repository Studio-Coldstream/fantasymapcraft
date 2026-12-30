//! The built-in packs that hold brushes are frozen per version (CO2 plan §2.1): a map does not
//! record which pack a brush came from, so a shipped version's content never changes and a brush a
//! saved map uses keeps drawing as it did. A changed pack takes a new version, recorded beside the
//! old ones (and `pack::resolve_brush` refuses another pack that defines one of its brushes
//! differently, so nothing shadows it). Packs without brushes are not frozen here: a map pins
//! those exactly (their content hash), and nothing resolves through them by id alone.

/// Every (pack, version, content digest) a built-in pack with brushes has shipped with since the
/// freeze, oldest first per pack; never edit an entry. A changed pack bumps its version and adds a
/// row.
const BUILT_IN_RECORD: &[(&str, u32, &str)] = &[
    // sorted
    ("basics", 1, "fddab8491c89f77ccf6c73c2f1c71cc11192b3e660babaab8494e19eacb0391d"),
    ("development", 1, "ec6b7a80a5d59a2a439f071d578d6a893162fee6ea1ece8fca61e3b1681f7466"),
    ("development", 2, "099f5226ba36f08020f3f432ba5c765bb8313d972c6ba96975447ec5a97a1131"),
    ("development", 3, "c8b37f22eac55368fb21ad7a42e1f09d966dc9d806ff49d6bfb325a5a09f90b0"),
    ("development", 4, "544e7fb6040be342b3cf1d908a9cae35174ee54b33def0e3a2b3a5f43e0986c6"),
    ("shores", 1, "ae32668db7ab1d6315890316a636f3d0498e76241afc77a2f8fbf9a8d638b366"),
];

#[test]
fn built_in_packs_keep_their_content_hash() {
    let mut with_brushes = 0;
    for pack in fantasymapcraft_tools::packs::host_packs().unwrap() {
        if pack.brushes().next().is_none() {
            continue;
        }
        with_brushes += 1;
        let (id, version) = (pack.manifest().id.as_str().to_owned(), pack.manifest().version);
        let digest: String = pack.content_hash().iter().map(|b| format!("{b:02x}")).collect();
        let recorded: Vec<&str> = BUILT_IN_RECORD.iter().filter(|(p, v, _)| *p == id && *v == version).map(|(.., d)| *d).collect();
        assert_eq!(
            recorded,
            [digest.as_str()],
            "built-in pack {id} {version} holds brushes and has the content digest {digest}: a shipped version never changes, so if its files changed, bump its version and record the new (pack, version, digest) in BUILT_IN_RECORD, keeping the old rows"
        );
    }
    assert!(with_brushes > 0, "no built-in pack holds brushes: the record guards nothing");
}

/// What `basics` took over from the packs of development is the same there: a stroke's shore, a sheet and a plain letter are as they
/// were, and a brush of one id and version is one brush in whatever pack it is found (`pack::resolve_brush` refuses it otherwise).
#[test]
fn basics_has_the_brushes_papers_and_letters_there_were() {
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    let of = |id: &str| packs.iter().find(|p| p.manifest().id.as_str() == id).unwrap();
    let (basics, development, shores) = (of("basics"), of("development"), of("shores"));
    assert_eq!(basics.brushes().collect::<Vec<_>>(), shores.brushes().collect::<Vec<_>>());
    // Byte for byte: under the manifest of `shores` these files are that very pack.
    let manifest = "\nformat = 1\nid = \"shores\"\nversion = 1\nname = \"Shores (built in)\"\nlicence = \"MIT OR Apache-2.0\"\nmodes = [\"world\"]\n";
    let files: [(&str, &[u8]); 4] = [
        ("pack.toml", manifest.as_bytes()),
        ("brushes/land-beach.toml", include_bytes!("../../../../packs/basics/brushes/land-beach.toml")),
        ("brushes/land-ragged.toml", include_bytes!("../../../../packs/basics/brushes/land-ragged.toml")),
        ("brushes/land-rocky.toml", include_bytes!("../../../../packs/basics/brushes/land-rocky.toml")),
    ];
    let same = fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
    assert_eq!(same.content_hash(), shores.content_hash());
    assert_eq!(basics.papers().collect::<Vec<_>>(), development.papers().collect::<Vec<_>>());
    let letters = |p: &fantasymapcraft_pack::Pack| p.themes().map(|t| (t.modes.clone(), t.texts.clone())).collect::<Vec<_>>();
    assert_eq!(letters(basics), letters(development));
    let colours = |p: &fantasymapcraft_pack::Pack| p.palettes().map(|p| (p.mode, format!("{:?}", p.roles))).collect::<Vec<_>>();
    assert_eq!(colours(basics), colours(development));
}

/// Every face a host pack's text style names is one a font build compiles in (the craft-fonts
/// faces, `platform::LABEL_FONT_HASHES`, and those kept here, `platform::KEPT_FACES`, D257 and D264),
/// by family, version and hash: a
/// style naming any other face draws none of its labels.
#[test]
fn every_face_a_host_packs_text_style_names_is_one_a_font_build_gives() {
    let kept = fantasymapcraft_platform::KEPT_FACES.iter().map(|&(family, style, hash, _)| (family, style, hash));
    let given: Vec<_> = fantasymapcraft_platform::LABEL_FONT_HASHES.iter().copied().chain(kept).collect();
    let mut named = 0;
    for pack in fantasymapcraft_tools::packs::host_packs().unwrap() {
        for theme in pack.themes() {
            for (id, style) in &theme.texts {
                for font in &style.fonts {
                    let sha: String = font.sha256.iter().map(|b| format!("{b:02x}")).collect();
                    let known = given.iter().any(|(family, face, hash)| {
                        font.family == format!("{family} {face}") && sha == *hash && font.version.as_str() == format!("sha256.{}", &hash[..32])
                    });
                    assert!(
                        known,
                        "{} {}: {id} names {} {}, which no font build gives",
                        pack.manifest().id.as_str(),
                        theme.id.as_str(),
                        font.family,
                        font.version.as_str()
                    );
                    named += 1;
                }
            }
        }
    }
    assert!(named > 0, "no host pack names a face: the check guards nothing");
}

/// A new map names its look and the packs it draws from, so every symbol slot and text style gives the same whatever
/// packs are loaded beside them and in whatever order, and what a map from before that was drawn with in our packs' own order.
#[test]
fn a_new_map_draws_the_same_whatever_order_the_packs_are_loaded_in() {
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_derive::{Budget, CancelToken, Resolved, Resolver, Work, map_look, map_packs};
    use fantasymapcraft_doc::{MapKind, SymbolChoice};
    use fantasymapcraft_engine::Session;
    use fantasymapcraft_tools::packs::{host_look, host_packs};
    let registry = fantasymapcraft_tools::registry().unwrap();
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let mut s = Session::new().with_look(host_look(kind).unwrap()).with_packs(host_packs().unwrap());
        crate::call(&registry, &mut s, "map.new", serde_json::json!({ "kind": kind })).unwrap();
        let map = s.map().unwrap().clone();
        // The brush packs from development are for the maps that name them.
        let left = |p: &fantasymapcraft_pack::Pack| ["development", "shores"].contains(&p.manifest().id.as_str());
        for pack in s.packs().iter().filter(|p| p.brushes().next().is_some() && !left(p)) {
            assert!(map.packs().iter().any(|r| r.content_hash == pack.content_hash()), "{kind:?} pins {}", pack.manifest().name);
        }
        let old = crate::naming_no_look(&s, s.look().unwrap().clone());
        let mut slots: Vec<_> = s
            .packs()
            .iter()
            .flat_map(|p| p.symbols().map(move |y| (p, y)))
            .filter(|(p, y)| y.mode() == s.look().unwrap().mode && !p.only_lent(y.slot(), y.mode()))
            // Kinds only the placeholder shapes have are for the maps from before that name them.
            .filter(|(p, _)| p.manifest().id.as_str() != fantasymapcraft_tools::packs::DEV_WORLD)
            .map(|(_, y)| y.slot().clone())
            .collect();
        slots.sort();
        slots.dedup();
        assert!(!slots.is_empty());
        let drawn = |map: &fantasymapcraft_doc::Map, packs: &[std::sync::Arc<fantasymapcraft_pack::Pack>]| {
            let look = s.look().unwrap();
            let cancel = CancelToken::new();
            let (mut resolver, mut work) = (Resolver::of(Some(map), packs, look), Work::new(Budget::default(), &cancel, &fantasymapcraft_derive::NoProgress));
            let symbols: Vec<_> = slots
                .iter()
                .map(|slot| {
                    let slot = fantasymapcraft_doc::RefId::new(slot.as_str()).unwrap();
                    match resolver.resolve(packs, look.mode, &SymbolChoice::Slot { slot, variant_seed: Seed(7) }, &mut work).unwrap() {
                        Resolved::Art { pack, symbol, .. } => Some((packs[pack].content_hash(), symbol.id().clone())),
                        Resolved::Missing { .. } => None,
                    }
                })
                .collect();
            (symbols, fantasymapcraft_tools::label::styles(look, &map_packs(map, packs, Some(look))))
        };
        let reversed: Vec<_> = s.packs().iter().rev().cloned().collect();
        let now = drawn(&map, s.packs());
        assert!(now.0.iter().all(Option::is_some), "{kind:?}: {:?}", slots.iter().zip(&now.0).filter(|(_, f)| f.is_none()).collect::<Vec<_>>());
        assert_eq!(now, drawn(&map, &reversed), "{kind:?}: the order loaded decides nothing");
        assert_eq!(now.0, drawn(old.map().unwrap(), s.packs()).0, "{kind:?}: as before maps named their packs");
        assert!(map_look(&map, &reversed).is_some());
    }
}

/// What is worked out from a map's symbols, beside what is drawn, does not hang on the packs loaded beside its own either:
/// where a fill puts them and what it may hold, the colours one offers and the room it takes.
#[test]
fn fills_colours_and_boxes_are_the_same_whatever_packs_are_loaded_beside_the_maps_own() {
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work, instance_list, symbol_roles};
    use fantasymapcraft_doc::{MapKind, Payload};
    use fantasymapcraft_engine::Session;
    use fantasymapcraft_tools::packs::{host_look, host_packs};
    use serde_json::json;
    let registry = fantasymapcraft_tools::registry().unwrap();
    // A pack the map does not name, with art for a slot that only the last of the map's own has, and that it lets fill areas.
    let cave = include_str!("../../packs/dev-world/symbols/mountain-a.toml").replace("terrain.mountain", "landmark.cave");
    let made = |beside: bool| {
        let mut packs: Vec<_> = host_packs().unwrap().into();
        if beside {
            packs.reverse();
            packs.insert(0, std::sync::Arc::new(crate::look::winter_with(1, "#ffffff", &cave)));
        }
        let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(packs);
        let mut run = |tool: &str, params| crate::call(&registry, &mut s, tool, params).map(|o| o.value);
        let fill = |slot: &str| json!({"polygon":[crate::scatter::rect(-300.0, -300.0, 300.0, 300.0)],"mix":[{"slot":slot}],"keep_on_land":true,"seed":3});
        run("map.new", json!({"kind":"world","seed":4})).unwrap();
        run("land.fill_polygon", json!({"rings":[[[-400,-400],[400,-400],[400,400],[-400,400]]]})).unwrap();
        run("symbol.place", json!({"slot":"landmark.cave","x":30,"y":30,"seed":1})).unwrap();
        run("scatter.fill", fill("terrain.mountain")).unwrap();
        assert!(run("scatter.fill", fill("landmark.cave")).is_err(), "none of the map's packs lets it fill areas");
        let map = s.map().unwrap();
        let (cancel, look) = (CancelToken::new(), s.look().unwrap());
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let symbols: Vec<_> = map
            .objects()
            .iter()
            .filter_map(|o| if let Payload::Instance { choice, xform, .. } = o.payload() { Some((choice, xform)) } else { None })
            .map(|(choice, xform)| {
                let roles = symbol_roles(s.packs(), look, Some(map), choice, &Default::default(), &mut work).unwrap();
                (xform.point(), roles, instance_list(s.packs(), look, Some(map), choice, xform, 1.0, &mut work).unwrap().unwrap().1)
            })
            .collect();
        assert!(symbols.len() > 10, "{}", symbols.len());
        symbols
    };
    let (alone, beside) = (made(false), made(true));
    for (n, (a, b)) in alone.iter().zip(&beside).enumerate() {
        assert_eq!(a, b, "symbol {n}");
    }
    assert_eq!(alone.len(), beside.len());
}

/// A map whose look's pack is not loaded is drawn in the host's, its symbols still only from the packs it names, and
/// `symbol.used` says so.
#[test]
fn a_symbol_only_another_pack_has_is_not_counted_as_found_while_the_look_is_missing() {
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_engine::Session;
    use fantasymapcraft_tools::packs::{WORLD_MARKER, WORLD_PARCHMENT, WORLD_PENCIL, host_look, host_packs};
    use serde_json::json;
    let registry = fantasymapcraft_tools::registry().unwrap();
    let look = || host_look(MapKind::World).unwrap();
    let mut s = Session::new().with_look(look()).with_packs(host_packs().unwrap());
    crate::call(&registry, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    crate::call(&registry, &mut s, "symbol.place", json!({"slot":"landmark.cave","x":30,"y":30,"seed":1})).unwrap();
    let cave = include_str!("../../packs/dev-world/symbols/mountain-a.toml").replace("terrain.mountain", "landmark.cave");
    let left = host_packs().unwrap().into_iter().filter(|p| ![WORLD_PARCHMENT, WORLD_PENCIL, WORLD_MARKER].contains(&p.manifest().id.as_str()));
    let packs = left.chain([std::sync::Arc::new(crate::look::winter_with(1, "#ffffff", &cave))]);
    let mut s = Session::with_map(s.map().unwrap().clone(), None).unwrap().with_look(look()).with_packs(packs);
    let used = crate::call(&registry, &mut s, "symbol.used", json!({})).unwrap().value;
    assert_eq!(used["unresolved"], 1, "{used}");
}

/// #992: a map made with an earlier version of a pack still draws the symbols picked from it by name, one placed, one of a
/// fill, when the newer version loaded records that they are the same drawings; what it stores stays as it was. One the
/// newer version places in another size, or did not have then, is missing and said to be.
#[test]
fn a_symbol_picked_from_an_earlier_version_is_drawn_from_the_newer_one_only_when_it_is_the_same() {
    use fantasymapcraft_base::Explain;
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work, instance_list, symbol_roles};
    use fantasymapcraft_doc::{Bookkeeping, LoadedMap, Map, MapKind, Payload, SymbolChoice};
    use fantasymapcraft_engine::Session;
    use fantasymapcraft_tools::packs::{WORLD_PENCIL, host_look, host_packs, world_pencil_pack};
    use serde_json::{Value, json};
    let registry = fantasymapcraft_tools::registry().unwrap();
    let session = |s: Session| s.with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap());
    let mut s = session(Session::new());
    let item = |item: &str| json!({"item":item,"pack":WORLD_PENCIL,"x":30,"y":30});
    let forest =
        json!({"polygon":[crate::scatter::rect(-300.0, -300.0, 300.0, 300.0)],"mix":[{"item":"broadleaf.1","pack":WORLD_PENCIL}],"keep_on_land":true,"seed":3});
    let mut fill = 0;
    for (tool, params) in [
        ("map.new", json!({"kind":"world","seed":4})),
        ("land.fill_polygon", json!({"rings":[[[-400,-400],[400,-400],[400,400],[-400,400]]]})),
        ("look.apply", json!({"pack":WORLD_PENCIL,"look":"ink"})),
        ("symbol.place", item("cave.1")),
        ("scatter.fill", forest),
    ] {
        let out = crate::call(&registry, &mut s, tool, params).unwrap().value;
        fill = out["fill"].as_u64().unwrap_or(fill);
    }
    // The map as it would be, made with the earlier version `version` of Pencil.
    let pack = world_pencil_pack().unwrap();
    fn renamed(v: &mut Value, to: &Value) {
        match v {
            Value::Object(o) if o.get("id") == Some(&to["id"]) && o.contains_key("content_hash") => *v = to.clone(),
            Value::Object(o) => o.values_mut().for_each(|v| renamed(v, to)),
            Value::Array(a) => a.iter_mut().for_each(|v| renamed(v, to)),
            _ => {}
        }
    }
    let made_with = |map: &Map, version: u32| {
        let was = pack.ledger().unwrap().earlier.iter().rev().find(|e| e.version.get() == version).unwrap();
        let mut text = serde_json::to_value(map).unwrap();
        renamed(&mut text, &json!({"id":WORLD_PENCIL,"version":version,"content_hash":was.content_hash}));
        serde_json::from_value::<LoadedMap>(text).unwrap().into_map(&mut Bookkeeping::default()).unwrap()
    };
    let picked = |s: &Session| {
        let map = s.map().unwrap();
        let (cancel, look) = (CancelToken::new(), s.look().unwrap());
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let picked = map.objects().iter().filter_map(|o| match o.payload() {
            Payload::Instance { choice: choice @ SymbolChoice::Pinned { .. }, xform, .. } => Some((choice, xform)),
            _ => None,
        });
        let shown = picked.map(|(choice, xform)| {
            let roles = symbol_roles(s.packs(), look, Some(map), choice, &Default::default(), &mut work).unwrap();
            (roles, instance_list(s.packs(), look, Some(map), choice, xform, 1.0, &mut work).unwrap().unwrap().1)
        });
        shown.collect::<Vec<_>>()
    };
    let refs = |s: &Session| {
        let mut versions: Vec<u32> = Vec::new();
        for o in s.map().unwrap().objects().iter() {
            let choices = match o.payload() {
                Payload::Instance { choice, .. } => vec![choice],
                Payload::FillArea(f) => f.mix.iter().map(|m| &m.symbol).collect(),
                _ => vec![],
            };
            versions.extend(choices.into_iter().filter_map(|c| if let SymbolChoice::Pinned { pack, .. } = c { Some(pack.version) } else { None }));
        }
        versions.sort_unstable();
        versions.dedup();
        versions
    };
    let now = s.map().unwrap().clone();
    let shown = picked(&s);
    assert!(shown.len() > 10 && shown.iter().all(|(roles, _)| roles.is_some()), "{}", shown.len());

    let mut before = session(Session::with_map(made_with(&now, 8), None).unwrap());
    assert_eq!(picked(&before), shown, "the same drawings in the same places");
    let used = crate::call(&registry, &mut before, "symbol.used", json!({})).unwrap().value;
    assert_eq!(used["unresolved"], 0, "{used}");
    crate::call(&registry, &mut before, "scatter.update", json!({"fill":fill,"seed":5})).unwrap();
    assert_eq!(refs(&before), [8], "what the map names stays, though its fill was laid again");

    // One picked now is the loaded version's, whether that is new in it or not, and named so; without its pack named it is
    // still the map's look's own. What was picked before stays.
    for params in [item("low-mountain.1"), item("castle.2"), json!({"item":"low-mountain.1","x":0,"y":0})] {
        let out = crate::call(&registry, &mut before, "symbol.place", params.clone()).unwrap().value;
        assert_eq!(out["placed"]["pack"], WORLD_PENCIL, "{params}");
    }
    assert_eq!(refs(&before), [8, pack.manifest().version]);
    let used = crate::call(&registry, &mut before, "symbol.used", json!({})).unwrap().value;
    assert_eq!(used["unresolved"], 0, "{used}");

    // Version 5 made the trees smaller (D253); the cave is as it was.
    let mut old = session(Session::with_map(made_with(&now, 4), None).unwrap());
    let drawn = picked(&old).into_iter().filter(|(roles, _)| roles.is_some()).count();
    assert_eq!(drawn, 1, "the cave, and no tree of another size");
    let used = crate::call(&registry, &mut old, "symbol.used", json!({})).unwrap().value;
    assert!(used["unresolved"].as_u64().unwrap() >= shown.len() as u64 - 1, "{used}");
    let refused = crate::call(&registry, &mut old, "scatter.update", json!({"fill":fill,"seed":5})).unwrap_err().message().english();
    assert!(refused.contains("broadleaf.1") && refused.contains("version 4"), "{refused}");
    // As the refusal says: one chosen from the loaded version takes its place, alone or in the whole fill.
    let gone = |s: &mut Session| crate::call(&registry, s, "symbol.used", json!({})).unwrap().value["unresolved"].as_u64().unwrap();
    let before = gone(&mut old);
    let tree = old.map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Instance { area: Some(_), .. })).unwrap().id().raw();
    crate::call(&registry, &mut old, "symbol.swap", json!({"ids":[tree],"item":"broadleaf.1","pack":WORLD_PENCIL})).unwrap();
    assert_eq!(gone(&mut old), before - 1);
    crate::call(&registry, &mut old, "scatter.update", json!({"fill":fill,"mix":[{"item":"broadleaf.1","pack":WORLD_PENCIL}]})).unwrap();
    assert_eq!(gone(&mut old), 0);

    // A drawing version 9 brought was never in version 8.
    crate::call(&registry, &mut s, "symbol.place", item("low-mountain.1")).unwrap();
    let mut never = session(Session::with_map(made_with(s.map().unwrap(), 8), None).unwrap());
    let used = crate::call(&registry, &mut never, "symbol.used", json!({})).unwrap().value;
    assert_eq!(used["unresolved"], 1, "{used}");
}

/// A map that names a castle, a bridge and a cave by their exact drawings, made with the versions of Parchment and Marker before
/// their walls had the paper's colour: the castle and the bridge are shown as they are drawn now, said once with their count, the
/// cave as it was, and none as a placeholder. The map keeps the names until it is told to take those of now, in one undo step,
/// and looks no other way after it.
#[test]
fn symbols_drawn_anew_take_the_place_of_the_ones_a_map_names_and_it_is_said_once() {
    use fantasymapcraft_base::Explain;
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Notice, Work};
    use fantasymapcraft_doc::{Bookkeeping, LoadedMap, MapKind, Payload, SymbolChoice};
    use fantasymapcraft_engine::Session;
    use fantasymapcraft_tools::packs::{
        WORLD_MARKER, WORLD_PARCHMENT, WORLD_PENCIL, host_look, host_packs, world_marker_pack, world_parchment_pack, world_pencil_pack,
    };
    use serde_json::{Value, json};
    let registry = fantasymapcraft_tools::registry().unwrap();
    let session = |s: Session| s.with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap());
    let mut s = session(Session::new());
    crate::call(&registry, &mut s, "map.new", json!({"kind":"world","seed":4})).unwrap();
    crate::call(&registry, &mut s, "land.fill_polygon", json!({"rings":[[[-400,-400],[400,-400],[400,400],[-400,400]]]})).unwrap();
    let picks = [
        ("castle.1", WORLD_PARCHMENT),
        ("castle.2", WORLD_PARCHMENT),
        ("bridge.1", WORLD_PENCIL),
        ("cave.1", WORLD_PARCHMENT),
        ("castle.1", WORLD_MARKER),
        ("broadleaf.1", WORLD_MARKER),
    ];
    for (i, (item, pack)) in picks.into_iter().enumerate() {
        crate::call(&registry, &mut s, "symbol.place", json!({"item":item,"pack":pack,"x":-300 + 100 * i as i64,"y":30})).unwrap();
    }
    let trees = json!({"polygon":[crate::scatter::rect(-300.0, 100.0, 300.0, 300.0)],"mix":[{"item":"broadleaf.1","pack":WORLD_PARCHMENT}],"keep_on_land":true,"seed":3});
    crate::call(&registry, &mut s, "scatter.fill", trees).unwrap();
    // As the versions before their walls were drawn anew made it.
    let mut text = serde_json::to_value(s.map().unwrap()).unwrap();
    fn renamed(v: &mut Value, to: &Value) {
        match v {
            Value::Object(o) if o.get("id") == Some(&to["id"]) && o.contains_key("content_hash") => *v = to.clone(),
            Value::Object(o) => o.values_mut().for_each(|v| renamed(v, to)),
            Value::Array(a) => a.iter_mut().for_each(|v| renamed(v, to)),
            _ => {}
        }
    }
    // Each with the version that drew them anew.
    for (pack, anew) in [(world_parchment_pack(), 11), (world_pencil_pack(), 12), (world_marker_pack(), 2)] {
        let pack = pack.unwrap();
        let was = pack.ledger().unwrap().earlier.iter().rfind(|e| e.version.get() < anew).unwrap();
        renamed(&mut text, &json!({"id":pack.manifest().id.as_str(),"version":was.version,"content_hash":was.content_hash}));
    }
    let map = serde_json::from_value::<LoadedMap>(text).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    let hash = map.semantic_hash();
    let mut old = session(Session::with_map(map, None).unwrap());
    let drawn = |s: &Session| {
        let cancel = CancelToken::new();
        let map = s.map().unwrap();
        let area = fantasymapcraft_geom::GridRect::new(
            fantasymapcraft_geom::GridPoint::new(-400 * 1024, -400 * 1024),
            fantasymapcraft_geom::GridPoint::new(400 * 1024, 400 * 1024),
        );
        let packs = s.packs();
        let fonts = fantasymapcraft_derive::Fonts::default();
        let view = fantasymapcraft_derive::View { id: fantasymapcraft_derive::ViewId(0), map, packs, fonts: &fonts, workers: &fantasymapcraft_derive::InOrder };
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        fantasymapcraft_derive::build_display_list(
            view,
            s.look().unwrap(),
            fantasymapcraft_derive::Lod::FULL,
            area,
            &fantasymapcraft_derive::Partition::none(),
            &mut work,
        )
        .unwrap()
    };
    let before = drawn(&old);
    assert!(before.list.placeholders().next().is_none(), "{:?}", before.notices);
    let said: Vec<_> = before.notices.iter().filter(|n| matches!(n, Notice::Redrawn { .. })).map(|n| n.message().english()).collect();
    assert_eq!(said, ["3 symbols are shown as they are drawn now (bridge, castle)."]);
    assert_eq!(old.map().unwrap().semantic_hash(), hash, "opening and drawing change nothing");

    let undos = |s: &Session| s.history().undo_steps().count();
    let steps = undos(&old);
    let out = crate::call(&registry, &mut old, "symbol.renew", json!({})).unwrap().value;
    assert!(out["renamed"].as_u64().unwrap() > picks.len() as u64 && out["left"] == 0 && out["locked"] == 0, "{out}");
    assert_eq!(undos(&old), steps + 1);
    let after = drawn(&old);
    assert_eq!(after.list, before.list, "it looks no other way");
    assert!(!after.notices.iter().any(|n| matches!(n, Notice::Redrawn { .. })), "{:?}", after.notices);
    for o in old.map().unwrap().objects().iter() {
        if let Payload::Instance { choice: SymbolChoice::Pinned { pack, .. }, .. } = o.payload() {
            assert!(host_packs().unwrap().iter().any(|p| p.content_hash() == pack.content_hash), "{pack:?}");
        }
    }
    let again = crate::call(&registry, &mut old, "symbol.renew", json!({})).unwrap();
    assert!(again.value["renamed"] == 0 && !again.notices.is_empty(), "{}", again.value);
    let renewed = old.map().unwrap().semantic_hash();
    crate::call(&registry, &mut old, "history.undo", json!({})).unwrap();
    assert_eq!(old.map().unwrap().semantic_hash(), hash);
    crate::call(&registry, &mut old, "history.redo", json!({})).unwrap();
    assert_eq!(old.map().unwrap().semantic_hash(), renewed);
}
