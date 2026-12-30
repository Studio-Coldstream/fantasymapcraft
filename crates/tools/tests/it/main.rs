//! Behaviour tests; all geometry and map data are generated here for these tests.
mod absent;
mod adapt;
mod battle;
mod biome;
mod body;
mod carried;
mod cave;
mod chain;
mod copy_paste;
mod crop;
mod dress;
mod durability;
mod erase;
mod facing;
mod finish;
mod ground;
mod group;
mod houses;
mod hunt;
mod joins;
mod junction;
mod kept;
mod label;
mod label_arrange;
mod land;
mod landmarks;
mod later;
mod layer;
mod line;
mod lists;
mod look;
mod marked;
mod measure;
mod move_land;
mod move_objects;
mod object;
mod packs;
mod packs_live;
mod paper;
mod pier;
mod places;
mod preview;
mod ranges;
mod realm;
mod reference;
mod registry;
mod resize;
mod river;
mod room_carry;
mod rooms;
mod scatter;
mod select;
mod shelf;
mod stands;
mod surface;
mod symbol;
mod vtt;
mod walls;
mod woods;
mod world;

use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_engine::{Authority, Caller, Outcome, Refusal, Registry, Session};
use serde_json::{Value, json};

fn call(r: &Registry, s: &mut Session, name: &str, params: Value) -> Result<Outcome, Refusal> {
    r.invoke(s, name, params, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress)
}
/// `s`'s map as one made before maps named their look and packs, drawn in `look`: the session's, over every loaded pack.
fn naming_no_look(s: &Session, look: fantasymapcraft_pack::Look) -> Session {
    let map = s.map().unwrap().with_look(fantasymapcraft_doc::MapLook::default(), Vec::new()).unwrap();
    Session::with_map(map, Some(look)).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone())).with_fonts(fantasymapcraft_tools::host_fonts())
}
fn session() -> Session {
    let mut s = Session::new();
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"world"})).unwrap();
    s
}
fn fill(s: &mut Session, rings: Value) -> u64 {
    let r = fantasymapcraft_tools::registry().unwrap();
    call(&r, s, "land.fill_polygon", json!({"rings":rings})).unwrap();
    let list = call(&r, s, "object.list", json!({})).unwrap();
    list.value["objects"][0]["id"].as_u64().unwrap()
}
fn square(s: &mut Session) -> u64 {
    fill(s, json!([[[0, 0], [10, 0], [10, 10], [0, 10]]]))
}
fn hash(s: &Session) -> fantasymapcraft_doc::SemanticHash {
    s.map().unwrap().semantic_hash()
}
/// A world map in a session that loaded the development pack and the development world symbols.
fn symbol_session() -> Session {
    let packs = [fantasymapcraft_engine::looks::development_pack().unwrap(), fantasymapcraft_tools::packs::dev_world_pack().unwrap()];
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(packs);
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"world"})).unwrap();
    // These pre-D181 synthetic scenes exercise legacy documents at their original sizes.
    let mut settings = s.map().unwrap().settings().clone();
    (settings.content_scale, settings.symbol_scale) = (None, None);
    Session::with_map(s.map().unwrap().with_settings(settings).unwrap(), s.look().cloned()).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone()))
}
/// Places a symbol and returns its id, in whatever layer it lies.
fn place(s: &mut Session, params: Value) -> u64 {
    let r = fantasymapcraft_tools::registry().unwrap();
    call(&r, s, "symbol.place", params).unwrap().value["ids"]["object"].as_u64().unwrap()
}

mod map_distance;
mod map_scale;
mod to_layer;
mod travel_grid;

mod layer_scale;

#[test]
fn every_tool_field_has_a_description_including_previews_and_updates() {
    let registry = fantasymapcraft_tools::registry().unwrap();
    fn check(schema: &Value, path: &str, missing: &mut Vec<String>) {
        if let Some(fields) = schema.get("properties").and_then(Value::as_object) {
            for (field, definition) in fields {
                if !definition["description"].as_str().is_some_and(|s| !s.trim().is_empty()) {
                    missing.push(format!("{path}.{field}"));
                }
            }
        }
        if let Some(object) = schema.as_object() {
            for (key, value) in object {
                check(value, &format!("{path}/{key}"), missing);
            }
        } else if let Some(array) = schema.as_array() {
            for (i, value) in array.iter().enumerate() {
                check(value, &format!("{path}/{i}"), missing);
            }
        }
    }
    let mut missing = Vec::new();
    for spec in registry.all() {
        let schema = registry.descriptor(spec);
        check(&schema["inputSchema"], spec.id, &mut missing);
    }
    assert!(missing.is_empty(), "Fields without descriptions: {}", missing.join(", "));
}

#[test]
fn update_descriptions_distinguish_retention_from_creation_defaults() {
    let registry = fantasymapcraft_tools::registry().unwrap();
    let scatter = registry.descriptor(registry.resolve("scatter.update").unwrap());
    assert!(scatter["inputSchema"]["properties"]["mix"]["description"].as_str().unwrap().contains("keep its existing mix"));
    let houses = registry.descriptor(registry.resolve("houses.row").unwrap());
    assert!(houses["summary"].as_str().unwrap().contains("existing row"));
    let quarter = registry.descriptor(registry.resolve("houses.quarter").unwrap());
    assert!(quarter["summary"].as_str().unwrap().contains("left out of a change stays"));
    for field in ["density", "variety", "yards", "yard_depth"] {
        for (tool, of) in [(&houses, "new row"), (&quarter, "new quarter")] {
            let text = tool["inputSchema"]["properties"][field]["description"].as_str().unwrap();
            assert!(text.contains(of) && !text.contains("when left out"), "{field}: {text}");
        }
    }
    // What `label.edit` leaves out stays too, though it is `label.add` with a default.
    let edit = registry.descriptor(registry.resolve("label.edit").unwrap());
    for field in ["text", "align"] {
        let text = edit["inputSchema"]["properties"][field]["description"].as_str().unwrap();
        assert!(text.contains("kept when left out"), "{field}: {text}");
    }
}

/// `object.describe`'s `settings` for `command` tell each parameter it takes, but for `besides` and those `left_out`.
pub(crate) fn tells_all(command: &str, settings: &Value, besides: &[&str]) {
    let registry = fantasymapcraft_tools::registry().unwrap();
    let schema = registry.descriptor(registry.resolve(command).unwrap());
    let takes: Vec<&String> = schema["inputSchema"]["properties"].as_object().unwrap().keys().collect();
    let untold: Vec<_> = takes.iter().filter(|k| settings.get(k.as_str()).is_none() && !besides.contains(&k.as_str())).collect();
    assert!(untold.is_empty(), "{command} can change {untold:?}, which object.describe does not tell");
    let unknown: Vec<_> = settings.as_object().unwrap().keys().filter(|k| !takes.contains(k)).collect();
    assert!(unknown.is_empty(), "{command} does not take {unknown:?}");
}

mod world_woods;
