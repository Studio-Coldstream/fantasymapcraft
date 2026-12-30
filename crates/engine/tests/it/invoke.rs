//! Invoking commands: queries agree with the document, parameters are bounded before parsing and
//! checked before `run`, and partial commands say so and never succeed.

use fantasymapcraft_base::Explain;
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, MapKind};
use fantasymapcraft_engine::{Authority, Caller, Effects, Session, Status, ToolError};
use serde_json::{Value, json};

use crate::{CITY_LOOK, LAND, WORLD_LOOK, add, call, call_text, look, new_map, registry, square, valid_cases, world_session};

#[test]
fn arrays_in_place_of_objects_never_reach_run() {
    let r = registry();
    let (mut session, _) = world_session();
    let empty = call(&r, &mut session, "map.describe", json!([])).unwrap_err();
    assert!(matches!(empty.error, ToolError::BadParams { .. }), "{:?}", empty.error);
    let nested = call(&r, &mut session, "render.preview", json!({ "area": [0, 0, 10, 10], "max_side": 32 })).unwrap_err();
    assert!(matches!(nested.error, ToolError::BadParams { .. }), "{:?}", nested.error);
    assert!(matches!(call_text(&r, &mut session, "render.preview", r#"{"area":[0,0,10,10]}"#).unwrap_err().error, ToolError::BadParams { .. }));
}

/// An array nested `depth` deep, built without recursion.
fn nested(depth: usize) -> Value {
    let mut v = json!(0);
    for _ in 0..depth {
        v = Value::Array(vec![v]);
    }
    v
}

#[test]
fn a_refused_deep_value_is_dropped_without_overflowing_the_stack() {
    // Far deeper than a small stack can drop recursively; refused (too deep, or no such command)
    // and torn down on a thread with a small stack.
    let r = std::sync::Arc::new(registry());
    let (known, unknown) = (nested(500_000), nested(500_000));
    let (mut session, _) = world_session();
    let worker = std::thread::Builder::new()
        .stack_size(256 << 10)
        .spawn(move || {
            let deep = call(&r, &mut session, "map.describe", known).unwrap_err().error;
            let missing = call(&r, &mut session, "no.such_command", unknown).unwrap_err().error;
            (deep, missing)
        })
        .unwrap();
    let (deep, missing) = worker.join().unwrap();
    assert!(matches!(deep, ToolError::TooDeep { .. }));
    assert!(matches!(missing, ToolError::UnknownTool { .. }));
}

/// Drops `v` one level at a time (the test's own deep values must not be dropped recursively).
fn dismantle(v: Value) {
    let mut stack = vec![v];
    while let Some(v) = stack.pop() {
        match v {
            Value::Array(a) => stack.extend(a),
            Value::Object(o) => stack.extend(o.into_iter().map(|(_, v)| v)),
            _ => {}
        }
    }
}

#[test]
fn the_public_parameter_checks_refuse_a_deep_value_without_recursing() {
    // Through `parse_params` and `Params::check`, also where the schema allows any value
    // (`settings.set`'s `value`), on a thread with a small stack; the caller keeps the value.
    let r = std::sync::Arc::new(registry());
    // Built by hand: `json!` would copy the deep value through `to_value`, recursively.
    let inside = Value::Object([("key".to_owned(), json!("a")), ("value".to_owned(), nested(500_000))].into_iter().collect());
    let bare = nested(500_000);
    let worker = std::thread::Builder::new()
        .stack_size(256 << 10)
        .spawn(move || {
            let direct = fantasymapcraft_engine::parse_params::<fantasymapcraft_engine::NoParams>(&bare).err().unwrap();
            let any = r.get("settings.set").unwrap().params.check(&inside).unwrap_err();
            let typed = fantasymapcraft_engine::parse_params::<fantasymapcraft_engine::tools::settings::SetSetting>(&inside).unwrap_err();
            dismantle(bare);
            dismantle(inside);
            (direct, any, typed)
        })
        .unwrap();
    let (direct, any, typed) = worker.join().unwrap();
    for e in [direct, any, typed] {
        assert!(matches!(e, ToolError::TooDeep { .. }), "{e:?}");
    }
}

#[test]
fn a_wide_value_is_refused_for_its_length() {
    let r = registry();
    let (mut session, _) = world_session();
    let wide = Value::Array(vec![json!(0); 1_000_000]);
    assert!(matches!(call(&r, &mut session, "map.describe", wide).unwrap_err().error, ToolError::TooLarge { .. }));
    // The compact length is measured exactly: a value just at the limit passes the bound.
    let max = r.get("settings.set").unwrap().limits.max_bytes as usize;
    let at = |n: usize| json!({ "key": "a", "value": "x".repeat(n) });
    let overhead = at(0).to_string().len();
    assert!(!matches!(call(&r, &mut session, "settings.set", at(max - overhead)).unwrap_err().error, ToolError::TooLarge { .. }));
    assert!(matches!(call(&r, &mut session, "settings.set", at(max - overhead + 1)).unwrap_err().error, ToolError::TooLarge { .. }));
}

#[test]
fn describe_agrees_with_the_map_and_follows_its_changes() {
    let r = registry();
    let (mut session, map) = world_session();
    let d = call(&r, &mut session, "map.describe", Value::Null).unwrap().value;
    assert_eq!(d["title"], map.meta().title.as_str());
    assert_eq!(d["semantic_hash"], map.semantic_hash().to_string());
    assert_eq!(d["objects"], map.objects().len());
    let kinds: Vec<&str> = d["layers"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect();
    assert_eq!(kinds, map.layers().iter().map(|l| l.kind.id()).collect::<Vec<_>>(), "core layers in the map's order");
    let land = d["layers"].as_array().unwrap().iter().find(|l| l["id"] == CoreKind::WorldLand.id()).unwrap();
    let held: u64 = land["nodes"].as_array().unwrap().iter().map(|n| n["objects"].as_u64().unwrap()).sum();
    assert_eq!(held, 1, "the land square is in the land layer");

    // Another object: the description changes with the map.
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().map_or(0, |id| id.raw()) + 1);
    let (more, _) = add(&map, CoreKind::WorldWater, square(&mut bk, -4096, -4096, 1024), &mut bk);
    let mut after = Session::with_map(more.clone(), Some(look(WORLD_LOOK))).unwrap();
    let d2 = call(&r, &mut after, "map.describe", json!({})).unwrap().value;
    assert_ne!(d2["semantic_hash"], d["semantic_hash"]);
    assert_eq!(d2["semantic_hash"], more.semantic_hash().to_string());
    assert!(d2["objects"].as_u64() > d["objects"].as_u64());
}

#[test]
fn preview_draws_the_map_and_says_what_it_does_not_draw_yet() {
    let r = registry();
    let (mut session, _) = world_session();
    let out = call(&r, &mut session, "render.preview", json!({ "area": { "x0": -256.0, "y0": -256.0, "x1": 512.0, "y1": 512.0 }, "max_side": 64 })).unwrap();
    let image = out.image.as_ref().unwrap();
    assert_eq!((image.width(), image.height()), (64, 64));
    let at = |x: u32, y: u32| {
        let i = ((y * image.width() + x) * 4) as usize;
        <[u8; 4]>::try_from(&image.rgba()[i..i + 4]).unwrap()
    };
    assert_eq!(at(32, 32), LAND, "the middle of the area is inside the land square");
    assert_ne!(at(2, 2), LAND, "a corner of the area is outside it");
    assert!(!out.notices.is_empty(), "flat fills are reported");
    assert_eq!(out.value["notices"].as_array().unwrap().len(), out.notices.len());
    assert_eq!(out.status, Status::Ready);

    // A wider area gives a wider image within the same side.
    let wide = call(&r, &mut session, "render.preview", json!({ "area": { "x0": 0.0, "y0": 0.0, "x1": 400.0, "y1": 100.0 }, "max_side": 64 })).unwrap();
    let wide = wide.image.unwrap();
    assert!(wide.width() > wide.height() && wide.width() <= 64);
}

#[test]
fn queries_need_a_map_and_previews_its_look() {
    let r = registry();
    assert_eq!(call(&r, &mut Session::new(), "map.describe", json!({})).unwrap_err().error, ToolError::NoMap);
    assert_eq!(call(&r, &mut Session::new(), "render.preview", json!({})).unwrap_err().error, ToolError::NoMap);
    let mut bk = Bookkeeping::default();
    let mut bare = Session::with_map(new_map(MapKind::World, &mut bk), None).unwrap();
    assert!(call(&r, &mut bare, "map.describe", json!({})).is_ok());
    assert_eq!(call(&r, &mut bare, "render.preview", json!({})).unwrap_err().error, ToolError::NoLook);
    assert!(Session::with_map(new_map(MapKind::World, &mut bk), Some(look(CITY_LOOK))).is_err(), "a City look cannot draw a World map");
}

#[test]
fn ready_commands_succeed_and_partial_ones_refuse_honestly() {
    let r = registry();
    let (session, _) = world_session();
    // The built-in brushes, for `brush.stroke`.
    let session = session.with_packs([crate::test_pack(), fantasymapcraft_engine::looks::development_pack().unwrap()]);
    // Undo needs a step to take back, and redo one taken back.
    let mut edited = session.clone();
    call(&r, &mut edited, "layer.add", json!({ "core": "world.land", "name": "Isles" })).unwrap();
    let mut undone = edited.clone();
    call(&r, &mut undone, "history.undo", json!({})).unwrap();
    // For those only a Battle map has.
    let battle = Session::with_map(new_map(MapKind::Battle, &mut Bookkeeping::default()), None).unwrap();
    for (id, params) in valid_cases() {
        let spec = r.get(id).unwrap();
        // Each case on its own copy of the session, so one edit does not change another's map.
        let mut session = match id {
            "history.undo" => edited.clone(),
            "history.redo" => undone.clone(),
            _ if !spec.modes.contains(MapKind::World) => battle.clone(),
            _ => session.clone(),
        };
        let map = session.map().unwrap().clone();
        if spec.status.is_ready() {
            match call(&r, &mut session, id, params) {
                Ok(out) if spec.effects.contains(Effects::EDITS) => {
                    assert_eq!(out.value["state"], "committed", "{id}");
                    assert_eq!(out.value["saved"], false, "{id}: nothing is saved to disk yet");
                    assert!(out.notices.iter().any(|n| n.english().contains("not saved")), "{id}");
                    assert_ne!(session.map().unwrap().semantic_hash(), map.semantic_hash(), "{id} changed the map");
                }
                Ok(_) => assert_eq!(session.map().unwrap().semantic_hash(), map.semantic_hash(), "{id}: a query changes nothing"),
                // A session holds one map; a job that touches files is refused for want of file
                // access before it runs (exports with files: tests/it/export.rs).
                Err(e) => assert!(
                    (id == "map.new" && e.error == ToolError::MapOpen) || (spec.effects.uses_files() && e.error == ToolError::NoFileAccess { tool: id }),
                    "{id}: {:?}",
                    e.error
                ),
            }
            continue;
        }
        // A partial command either refuses what it cannot do yet, or does what it can and says
        // with its result that it is partial.
        let refusal = match call(&r, &mut session, id, params) {
            Ok(out) => {
                assert!(matches!(out.status, Status::Partial { .. }), "{id}: a partial result says so");
                assert_eq!(out.value["state"], "committed", "{id}");
                continue;
            }
            Err(refusal) => refusal,
        };
        assert!(matches!(refusal.error, ToolError::NotYet { .. }), "{id}: {:?}", refusal.error);
        assert!(matches!(refusal.status, Some(Status::Partial { .. })), "{id}");
        assert!(!refusal.message().english().is_empty());
        assert_eq!(session.map().unwrap().semantic_hash(), map.semantic_hash(), "{id}: a refusal changes nothing");
    }
}

/// A setting is the app's: it changes with no map open, is the same for every session, and is no step in a map's history.
#[test]
fn a_setting_belongs_to_the_app_and_no_map() {
    let r = registry();
    let set = |session: &mut Session, key: &str, value: Value| call(&r, session, "settings.set", json!({ "key": key, "value": value }));
    let out = set(&mut Session::new(), "appearance.text_size", json!(150)).unwrap();
    assert_eq!(out.value["before"], 100);
    assert!(!out.notices.is_empty(), "nothing here keeps settings, and it says so");
    let (mut session, _) = world_session();
    let (map, steps) = (session.map().unwrap().semantic_hash(), session.history().len());
    assert_eq!(set(&mut session, "appearance.text_size", json!(200)).unwrap().value["before"], 150);
    assert_eq!((session.map().unwrap().semantic_hash(), session.history().len()), (map, steps));
    for (key, value) in [("appearance.text_size", json!(99)), ("appearance.theme", json!("plaid")), ("appearance", json!({})), ("canvas.grid", json!(true))] {
        let refused = set(&mut session, key, value).unwrap_err();
        assert!(matches!(refused.error, ToolError::BadParams { .. }), "{key}: {:?}", refused.error);
    }
    assert_eq!(r.settings().get().appearance.text_size, 200, "what is refused changes nothing");

    r.settings().keep(true);
    assert!(set(&mut session, "appearance.less_motion", json!(true)).unwrap().notices.is_empty(), "a host that keeps them has nothing to add");
}

/// No command sends the program anywhere: the addresses it looks for packages at are changed by the window alone. Two windows that each add one keep both, and
/// what one took away stays away.
#[test]
fn addresses_of_packages_are_the_persons_alone() {
    let r = registry();
    r.settings().set_package_addresses(vec!["/a".to_owned()]);
    for key in ["packages.addresses", "packages"] {
        let params = json!({ "key": key, "value": ["https://example.org/packages.toml"] });
        let refused = call(&r, &mut Session::new(), "settings.set", params).unwrap_err();
        assert!(matches!(refused.error, ToolError::BadParams { .. }), "{key}: {:?}", refused.error);
    }
    let before = r.settings().get();
    assert_eq!(before.packages.addresses, ["/a"]);
    let with = |all: &[&str]| {
        let cell = fantasymapcraft_engine::settings::SettingsCell::default();
        cell.set_package_addresses(all.iter().map(|a| (*a).to_owned()).collect());
        cell.get()
    };
    assert_eq!(with(&["/b"]).changes_since(&before, &with(&["/a", "/c"])).packages.addresses, ["/c", "/b"]);
}

#[test]
fn parameters_are_bounded_before_they_are_parsed() {
    let r = registry();
    let (mut session, _) = world_session();
    let max = r.get("map.describe").unwrap().limits;
    // Not JSON at all, but too long first: refused for its length, not its syntax.
    let long = "x".repeat(max.max_bytes as usize + 1);
    assert_eq!(call_text(&r, &mut session, "map.describe", &long).unwrap_err().error, ToolError::TooLarge { max_bytes: max.max_bytes });
    // Unclosed and too deep: refused for its depth.
    let deep = "[".repeat(usize::from(max.max_depth) + 1);
    assert_eq!(call_text(&r, &mut session, "map.describe", &deep).unwrap_err().error, ToolError::TooDeep { max_depth: max.max_depth });
    // Brackets inside strings do not count.
    let quoted = format!("{{\"a\": \"{}\"}}", "[".repeat(100));
    assert!(matches!(call_text(&r, &mut session, "map.describe", &quoted).unwrap_err().error, ToolError::BadParams { .. }));
    // The same bounds for parameters already in JSON form.
    let mut v = json!(1);
    for _ in 0..=max.max_depth {
        v = json!([v]);
    }
    assert_eq!(call(&r, &mut session, "map.describe", v).unwrap_err().error, ToolError::TooDeep { max_depth: max.max_depth });
    let big = json!({ "a": "x".repeat(max.max_bytes as usize) });
    assert_eq!(call(&r, &mut session, "map.describe", big).unwrap_err().error, ToolError::TooLarge { max_bytes: max.max_bytes });
    assert!(matches!(call_text(&r, &mut session, "map.describe", "{").unwrap_err().error, ToolError::BadJson { .. }));
    assert!(call_text(&r, &mut session, "map.describe", "").is_ok(), "no parameters");
}

#[test]
fn parameters_are_checked_before_run_and_the_mode_and_files_before_it_too() {
    let r = registry();
    // Checked before `run` looks for a map.
    let none = call(&r, &mut Session::new(), "map.describe", json!({ "verbose": true })).unwrap_err();
    assert!(matches!(none.error, ToolError::BadParams { .. }), "{:?}", none.error);
    let side = call(&r, &mut Session::new(), "render.preview", json!({ "max_side": 0 })).unwrap_err();
    assert!(matches!(side.error, ToolError::BadParams { .. }));
    // Land is a World layer.
    let mut bk = Bookkeeping::default();
    let mut city = Session::with_map(new_map(MapKind::City, &mut bk), Some(look(CITY_LOOK))).unwrap();
    let wrong = call(&r, &mut city, "land.fill_polygon", json!({ "rings": [[[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]]] })).unwrap_err();
    assert_eq!(wrong.error, ToolError::WrongMode { tool: "land.fill_polygon", kind: MapKind::City });
    // A cancelled invocation does not run.
    let (mut session, _) = world_session();
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancelled = r.invoke(&mut session, "map.describe", json!({}), &Authority::without_files(Caller::Ui), &cancel, &NoProgress).unwrap_err();
    assert_eq!(cancelled.error, ToolError::Cancelled);
    // Unknown names, cut when repeated back.
    let unknown = call(&r, &mut session, &"z".repeat(10_000), json!({})).unwrap_err();
    assert!(unknown.status.is_none());
    assert!(unknown.message().english().len() < 1000);
    // CLI names work as ids do.
    assert!(call(&r, &mut session, "map-describe", json!({})).is_ok());
}

/// R5 V3b (C10): `map.set_title` is where a title is trimmed and checked. It stores the title
/// without the spaces around it; a title that is empty once trimmed, or longer than `MAX_TITLE`,
/// is refused and changes nothing. The map has no lock: locked core layers never refuse it. The
/// title it already has writes nothing and says so, so it makes no undo step.
#[test]
fn map_set_title_trims_and_refuses_an_empty_title() {
    let r = registry();
    let (mut session, _) = world_session();
    for core in ["world.land", "world.water"] {
        call(&r, &mut session, "layer.set_locked", json!({ "core": core, "on": true })).unwrap();
    }
    let out = call(&r, &mut session, "map.set_title", json!({ "title": "   Isles of  Mist  " })).unwrap();
    assert_eq!(out.value["title"], "Isles of  Mist");
    assert_eq!(session.map().unwrap().meta().title, "Isles of  Mist", "trimmed at the ends only");
    let named = session.map().unwrap().semantic_hash();
    let same = call(&r, &mut session, "map.set_title", json!({ "title": "Isles of  Mist " })).unwrap();
    assert_eq!(same.value["changed"].as_bool(), Some(false));
    assert!(same.notices.iter().any(|m| m.english().contains("already has that title")), "the same title, said: {:?}", same.notices);
    for refused in [String::new(), " ".into(), "\t\n ".into(), "x".repeat(fantasymapcraft_doc::map::MAX_TITLE as usize + 1)] {
        let e = call(&r, &mut session, "map.set_title", json!({ "title": refused })).unwrap_err();
        assert!(matches!(e.error, ToolError::BadParams { .. }), "{:?}", e.error);
        assert_eq!(session.map().unwrap().semantic_hash(), named, "a refused title changes nothing");
    }
    call(&r, &mut session, "history.undo", json!({})).unwrap();
    assert_eq!(session.map().unwrap().meta().title, "Test map", "one undo step, the title change's: the same title made none");
}

#[test]
fn title_commands_refuse_controls_and_separators_without_changing_the_document() {
    let r = registry();
    for command in ["map.new", "map.set_title", "map-set-title"] {
        for title in ["a\nb", "a\u{7}b", "a\u{202e}b", "\u{2028}Old", "Old\u{2029}"] {
            let mut session = if command == "map.new" { Session::new() } else { world_session().0 };
            let before = session.map().map(|m| serde_json::to_value(m).unwrap());
            let params = if command == "map.new" { json!({"kind":"world","title":title}) } else { json!({"title":title}) };
            let error = call(&r, &mut session, command, params).unwrap_err();
            assert!(error.message().english().contains("title"), "{error:?}");
            assert_eq!(session.map().map(|m| serde_json::to_value(m).unwrap()), before, "{command}: {title:?}");
        }
    }
}

#[test]
fn a_legacy_title_opens_from_file_metadata_and_undo_restores_it() {
    use fantasymapcraft_doc::Bookkeeping;
    use fantasymapcraft_format::{Build, BundleLimits, Stamp, bundle};
    let title = "Old\n\u{7}\u{202e}\u{2028}\u{2029}";
    let map = world_session().0.map().unwrap().with_title(title).unwrap();
    let bytes = bundle::write(
        &map,
        &Bookkeeping::default(),
        fantasymapcraft_journal::Seq::ZERO,
        &Stamp::new("test", 0, 0).unwrap(),
        &BundleLimits::default(),
        Build::CURRENT,
    )
    .unwrap();
    let mut session = Session::from_bundle(&bytes, None, &BundleLimits::default()).unwrap();
    assert_eq!(session.map().unwrap().meta().title, title);
    let before = session.map().unwrap().semantic_hash();
    let r = registry();
    call(&r, &mut session, "map.set_title", json!({"title":"Clean"})).unwrap();
    call(&r, &mut session, "history.undo", json!({})).unwrap();
    assert_eq!(session.map().unwrap().semantic_hash(), before);
}

#[test]
fn name_parameter_refusals_keep_translatable_keys_and_literal_codes() {
    use fantasymapcraft_base::Arg;
    let r = registry();
    let (mut session, _) = world_session();
    for (name, kind, code) in [
        ("bad\u{0001}", "control character", "0001"),
        ("bad\u{2028}", "line or paragraph separator", "2028"),
        ("bad\u{202e}", "bidirectional control character", "202E"),
    ] {
        let error = call(&r, &mut session, "map.set_title", json!({"title":name})).unwrap_err();
        let m = error.message();
        assert_eq!(m.key(), format!("The parameters do not fit this command: `{{field}}` must not contain {kind} {{code}}"));
        assert_eq!(m.args().collect::<Vec<_>>(), vec![("field", &Arg::Literal("title".to_owned())), ("code", &Arg::Literal(format!("U+{code}")))]);
        assert_eq!(m.english(), format!("The parameters do not fit this command: `title` must not contain {kind} U+{code}"));
    }
}

#[test]
fn invalid_parameter_refusals_keep_translatable_keys_and_literal_fields() {
    use fantasymapcraft_base::Arg;
    let r = registry();
    let (mut session, _) = world_session();
    let error = call(&r, &mut session, "map.set_title", json!({"title":"   "})).unwrap_err();
    let m = error.message();
    assert_eq!(m.key(), "The parameters do not fit this command: `{field}` must not be empty");
    assert_eq!(m.args().collect::<Vec<_>>(), vec![("field", &Arg::Literal("title".to_owned()))]);
    assert_eq!(m.english(), "The parameters do not fit this command: `title` must not be empty");
}

/// D272: land without rings is over the page and past every edge of it, so no coast shows on a map of an inland region;
/// an empty list of rings is still refused.
#[test]
fn land_over_the_page_reaches_past_every_edge() {
    let r = registry();
    let (mut s, map) = world_session();
    let page = map.meta().extent;
    let out = call(&r, &mut s, "land.fill_polygon", json!({})).unwrap();
    let b = &out.value["bounds"];
    let at = |k: &str| b[k].as_f64().unwrap() * fantasymapcraft_base::QUANTA_PER_MU as f64;
    let (min, max) = (page.min(), page.max());
    assert!(at("x0") < min.x as f64 && at("y0") < min.y as f64 && at("x1") > max.x as f64 && at("y1") > max.y as f64, "{b}");
    assert!(call(&r, &mut s, "land.fill_polygon", json!({ "rings": [] })).is_err());
}

#[test]
fn upright_extent_matches_the_description_of_the_longer_side() {
    let r = registry();
    let mut session = Session::new();
    call(&r, &mut session, "map.new", json!({"kind": "world", "shape": "a4", "upright": true, "half_extent_mu": 100})).unwrap();
    let extent = session.map().unwrap().meta().extent;
    assert!(extent.max().y - extent.min().y > extent.max().x - extent.min().x);
    let half = 100 * fantasymapcraft_base::QUANTA_PER_MU;
    assert_eq!(extent.max().y - extent.min().y, 2 * half);
    let described = r.descriptor(r.resolve("map.new").unwrap());
    let words = described["inputSchema"]["properties"]["half_extent_mu"]["description"].as_str().unwrap();
    assert!(!words.contains("its width"), "an upright map's longer side is its height: {words}");
    assert!(words.contains("twice") && words.contains("upright"));
}
