//! Registration: what the registry refuses, and what every registered spec guarantees.

use fantasymapcraft_engine::tools::register_all;
use fantasymapcraft_engine::{
    Area, Authority, Effects, ModeSet, NoParams, Outcome, ParamLimits, Params, ReadWriteSet, Registry, RegistryError, Status, ToolError, ToolSpec, Tx,
};
use serde_json::Value;

use crate::registry;

fn run(_: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    Ok(Outcome::value(Value::Null))
}

fn spec(id: &'static str, area: Area) -> ToolSpec {
    ToolSpec {
        id,
        title: "Test",
        summary: "A command for the registry's tests.",
        beginner: "Test.",
        area,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<NoParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::none,
        run,
    }
}

#[test]
fn malformed_ids_are_refused_and_nothing_of_their_area_is_registered() {
    let long: &'static str = Box::leak(format!("map.{}", "a".repeat(61)).into_boxed_str());
    for id in ["", "map", "Map.new", "map.", ".new", "map..new", "map.new.", "map.a.b.c", "map.new_", "map.ne__w", "map.1new", "map.new-x", "map.né", long] {
        let mut r = Registry::new();
        let err = r.register(Area::Map, &[spec("map.fine", Area::Map), spec(id, Area::Map)]).unwrap_err();
        assert!(matches!(err, RegistryError::BadId { .. }), "{id:?}: {err:?}");
        assert!(r.is_empty(), "{id:?}: the valid spec of the refused batch was registered");
    }
    let mut r = Registry::new();
    assert!(r.register(Area::Map, &[spec("map.fine", Area::Map), spec("map.view.zoom_in", Area::Map)]).is_ok());
}

#[test]
fn duplicate_ids_wrong_areas_and_clashing_cli_names_are_refused() {
    let mut r = Registry::new();
    let dup = r.register(Area::Map, &[spec("map.one", Area::Map), spec("map.one", Area::Map)]).unwrap_err();
    assert!(matches!(dup, RegistryError::Duplicate { .. }));
    r.register(Area::Map, &[spec("map.one", Area::Map)]).unwrap();
    assert!(matches!(r.register(Area::Map, &[spec("map.one", Area::Map)]), Err(RegistryError::Duplicate { .. })), "a duplicate across calls");

    let wrong = r.register(Area::Layer, &[spec("map.two", Area::Layer)]).unwrap_err();
    assert!(matches!(wrong, RegistryError::WrongArea { .. }));
    let mismatch = r.register(Area::Map, &[spec("map.two", Area::Layer)]).unwrap_err();
    assert!(matches!(mismatch, RegistryError::WrongArea { .. }), "the spec's own area must agree");

    r.register(Area::Land, &[spec("land.fill_polygon", Area::Land)]).unwrap();
    let clash = r.register(Area::Land, &[spec("land.fill.polygon", Area::Land)]).unwrap_err();
    assert!(matches!(clash, RegistryError::CliNameTaken { .. }), "{clash:?}");
    assert!(r.get("land.fill.polygon").is_none());
}

#[test]
fn specs_with_empty_texts_or_bad_limits_are_refused() {
    let mut r = Registry::new();
    let empty = ToolSpec { title: " ", ..spec("map.a", Area::Map) };
    assert!(matches!(r.register(Area::Map, &[empty]), Err(RegistryError::BadText { .. })));
    let partial = ToolSpec { status: Status::Partial { what: "" }, ..spec("map.a", Area::Map) };
    assert!(matches!(r.register(Area::Map, &[partial]), Err(RegistryError::BadText { .. })));
    let limits = ToolSpec { limits: ParamLimits { max_bytes: 0, max_depth: 4 }, ..spec("map.a", Area::Map) };
    assert!(matches!(r.register(Area::Map, &[limits]), Err(RegistryError::BadLimits { .. })));
    let deep = ToolSpec { limits: ParamLimits { max_bytes: 10, max_depth: u8::MAX }, ..spec("map.a", Area::Map) };
    assert!(matches!(r.register(Area::Map, &[deep]), Err(RegistryError::BadLimits { .. })));
    assert!(r.is_empty());
}

#[test]
fn every_registered_spec_has_an_object_schema_that_matches_its_checks() {
    let r = registry();
    assert!(!r.is_empty());
    for s in r.all() {
        let schema = serde_json::to_value(s.params.schema()).unwrap();
        assert_eq!(schema["type"], "object", "{}", s.id);
        assert_eq!(schema["additionalProperties"], false, "{}: unknown parameters must be refused", s.id);
        let properties = schema["properties"].as_object().cloned().unwrap_or_default();
        for required in schema["required"].as_array().into_iter().flatten() {
            assert!(properties.contains_key(required.as_str().unwrap()), "{}: required {required} is not a property", s.id);
        }
        // What the schema allows to leave out is left out: a spec with nothing required takes `{}`.
        if schema["required"].as_array().is_none_or(|a| a.is_empty()) {
            assert!(s.params.check(&serde_json::json!({})).is_ok(), "{}: takes no required parameters but refuses {{}}", s.id);
        } else {
            assert!(s.params.check(&serde_json::json!({})).is_err(), "{}: requires parameters but takes {{}}", s.id);
        }
        assert!(s.params.check(&serde_json::json!({ "surely_not_a_parameter": 1 })).is_err(), "{}", s.id);
    }
}

#[test]
fn cli_names_are_unique_and_find_their_spec() {
    let r = registry();
    let mut names: Vec<String> = r.all().map(|s| s.cli_name()).collect();
    for s in r.all() {
        let name = s.cli_name();
        assert!(name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{name} is not a valid MCP tool name");
        assert_eq!(r.by_cli_name(&name).map(|f| f.id), Some(s.id));
        assert_eq!(r.resolve(&name).map(|f| f.id), Some(s.id));
        assert_eq!(r.resolve(s.id).map(|f| f.id), Some(s.id));
    }
    let n = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), n);
}

#[test]
fn the_order_is_by_id_whatever_the_registration_order() {
    let forward = registry();
    let mut backward = Registry::new();
    for area in Area::ALL.into_iter().rev() {
        let mut one = Registry::new();
        register_all(&mut one).unwrap();
        let mut specs: Vec<ToolSpec> = one.in_area(area).copied().collect();
        specs.reverse();
        backward.register(area, &specs).unwrap();
    }
    let ids: Vec<&str> = forward.all().map(|s| s.id).collect();
    assert_eq!(ids, backward.all().map(|s| s.id).collect::<Vec<_>>());
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn queries_are_read_only_and_file_writers_are_jobs() {
    let r = registry();
    let (_, map) = crate::world_session();
    for s in r.all() {
        let d = r.descriptor(s);
        let rw = (s.deps)(&serde_json::json!({}), Some(&map));
        if s.effects == Effects::READ_ONLY {
            assert!(d["annotations"]["readOnlyHint"].as_bool().unwrap(), "{}", s.id);
            assert!(rw.writes.is_empty() && rw.ids == 0, "{}: a query writes nothing", s.id);
        } else {
            assert!(!d["annotations"]["readOnlyHint"].as_bool().unwrap(), "{}", s.id);
        }
        if s.effects.uses_files() {
            assert!(s.effects.contains(Effects::LONG_JOB), "{}: a command that writes files runs as a job", s.id);
        }
        match s.status {
            Status::Ready => assert_eq!(d["status"]["ready"], true),
            Status::Partial { what } => {
                assert_eq!(d["status"]["ready"], false, "{}", s.id);
                assert_eq!(d["status"]["partial"], what, "{}", s.id);
            }
        }
    }
    assert!(r.get("map.describe").is_some_and(|s| s.status.is_ready()));
    assert!(r.get("render.preview").is_some_and(|s| s.status.is_ready()));
}
