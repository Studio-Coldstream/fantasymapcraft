//! The written schema of a map file (`docs/map-format.schema.json`, D303) against the reader: it is what the code gives, takes
//! every map the reader takes, and refuses what the reader refuses for its form. What it cannot say is listed in
//! `docs/map-format.md` §5.6, and tried here.

use fantasymapcraft_doc::{Bookkeeping, LoadedMap};
use fantasymapcraft_format::{BundleLimits, schema, zip};
use fantasymapcraft_testkit::validate;
use serde_json::{Value, json};

use crate::bundle_bytes;
use crate::spec::maps;
use fantasymapcraft_doc::RiverPreset;

const WRITTEN: &str = include_str!("../../../../docs/map-format.schema.json");

/// The two JSON entries of a map file, as the schema has them.
fn entries(file: &[u8]) -> Value {
    let read = zip::read(file, &BundleLimits::default()).unwrap();
    let entry = |n: usize| serde_json::from_slice::<Value>(&read[n].data).unwrap();
    json!({ "meta.json": entry(1), "document.json": entry(2) })
}

#[test]
fn the_written_schema_is_the_codes_own() {
    let now = serde_json::to_string_pretty(&schema::schema()).unwrap() + "\n";
    // Never the whole of either in the message.
    assert!(now == WRITTEN.replace("\r\n", "\n"), "docs/map-format.schema.json is old: cargo run -p fantasymapcraft-testkit --example schema");
    // No name of the code's own is left in a text that a reader without the code is given.
    let code = |word: &str| word.contains("::") || word.len() > 3 && word.contains('_') && word.chars().all(|c| c.is_ascii_uppercase() || c == '_');
    let mut texts = Vec::new();
    descriptions(&schema::schema(), &mut texts);
    let left: Vec<&String> = texts.iter().filter(|t| t.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':')).any(code)).collect();
    assert!(texts.len() > 100 && left.is_empty(), "{left:#?}");
}

fn descriptions(schema: &Value, out: &mut Vec<String>) {
    match schema {
        Value::Object(o) => {
            out.extend(o.get("description").and_then(Value::as_str).map(str::to_owned));
            o.values().for_each(|v| descriptions(v, out));
        }
        Value::Array(a) => a.iter().for_each(|v| descriptions(v, out)),
        _ => {}
    }
}

/// Every map this version writes fits, and those of development but for the second number they had.
#[test]
fn every_map_fits_the_schema() {
    let schema = schema::schema();
    for (map, bk) in maps() {
        let file = bundle_bytes(&map, &bk, 5);
        validate(&schema, &entries(&file)).unwrap_or_else(|e| panic!("{:?}: {e}", map.kind()));
        for old in [fantasymapcraft_testkit::newer::older(&file).unwrap(), fantasymapcraft_testkit::newer::draft(&file).unwrap()] {
            let mut old = entries(&old);
            assert!(validate(&schema, &old).is_err(), "it has a second number");
            old["meta.json"].as_object_mut().unwrap().remove("min_reader");
            validate(&schema, &old).unwrap_or_else(|e| panic!("{:?}, older: {e}", map.kind()));
        }
    }
}

/// Whether `text` fits `pattern`, of the form `^[a-z.]{1,64}$`: one set of characters, how many times.
fn matches(pattern: &str, text: &str) -> bool {
    let inner = pattern.strip_prefix("^[").and_then(|p| p.strip_suffix("}$")).unwrap_or_else(|| panic!("{pattern}"));
    let (set, times) = inner.split_once("]{").unwrap();
    let (least, most) = times.split_once(',').unwrap_or((times, times));
    let (mut allowed, mut rest) = (Vec::new(), set.chars().collect::<Vec<_>>().into_iter().peekable());
    while let Some(from) = rest.next() {
        let mut ahead = rest.clone();
        // A dash between two characters; at an end it is itself.
        if ahead.next() == Some('-')
            && let Some(to) = ahead.next()
        {
            allowed.push(from..=to);
            rest = ahead;
        } else {
            allowed.push(from..=from);
        }
    }
    let count = text.chars().count();
    (least.parse().unwrap()..=most.parse().unwrap()).contains(&count) && text.chars().all(|c| allowed.iter().any(|a| a.contains(&c)))
}

/// A number that is 0, for none, or from a least to a most, is that in the schema too: what the reader refuses between them, the schema does.
#[test]
fn the_schema_takes_the_numbers_the_reader_does() {
    use fantasymapcraft_doc::line::{BRIDGE_SIZES, MAX_ROUTE_WIDTH_MU, MIN_ROUTE_WIDTH_MU};
    let schema = schema::schema();
    let fits = |of: &str, field: &str, v: f64| {
        let mut one = schema["$defs"][of]["properties"][field].clone();
        // A bare number is judged alone.
        one["$defs"] = json!({});
        validate(&one, &json!(v)).is_ok()
    };
    let river = |v| json!({"amplitude_mu": 1.0, "wavelength_mu": 20.0, "mouth_width_mu": 4.0, "taper": 0.0, "jaggedness": 0.0, "bank_mu": v});
    let route = |v| json!({"casing_mu": v, "fill_mu": v});
    type Reads<'a> = &'a dyn Fn(f64) -> bool;
    let mut fill = serde_json::to_value(crate::fill_area(0, 100).payload).unwrap()["fill_area"].clone();
    let fill = std::cell::RefCell::new(&mut fill);
    let fields: [(&str, &str, [f64; 2], Reads<'_>); 6] = [
        ("FillArea", "bank_mu", [MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU], &|v| {
            fill.borrow_mut()["bank_mu"] = json!(v);
            serde_json::from_value::<fantasymapcraft_doc::FillArea>(fill.borrow().clone()).is_ok()
        }),
        ("RoadBridges", "size", BRIDGE_SIZES, &|v| serde_json::from_value::<fantasymapcraft_doc::RoadBridges>(json!({"size": v})).is_ok()),
        ("RiverBridge", "size", BRIDGE_SIZES, &|v| {
            serde_json::from_value::<fantasymapcraft_doc::RoadBridges>(json!({"over": [{"river": 5, "size": v}]})).is_ok()
        }),
        ("RiverPreset", "bank_mu", [MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU], &|v| serde_json::from_value::<RiverPreset>(river(v)).is_ok()),
        ("RouteStyle", "casing_mu", [MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU], &|v| serde_json::from_value::<fantasymapcraft_doc::RouteStyle>(route(v)).is_ok()),
        ("RouteStyle", "fill_mu", [MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU], &|v| serde_json::from_value::<fantasymapcraft_doc::RouteStyle>(route(v)).is_ok()),
    ];
    for (of, field, [least, most], reads) in fields {
        for (v, takes) in [(0.0, true), (least / 2.0, false), (least, true), ((least + most) / 2.0, true), (most, true), (most * 1.01, false), (-least, false)]
        {
            assert_eq!((reads(v), fits(of, field, v)), (takes, takes), "{of}.{field} at {v}");
        }
    }
}

/// The patterns say what the code takes for each kind of name (the validator here does not know patterns).
#[test]
fn the_patterns_of_the_schema_are_the_codes_rules() {
    use fantasymapcraft_brush_model::BrushId;
    type Rule<'a> = (&'a str, &'a dyn Fn(&str) -> bool);
    let ids: [Rule<'_>; 4] = [
        ("MapId", &|s| s.parse::<fantasymapcraft_base::MapId>().is_ok()),
        ("RefId", &|s| fantasymapcraft_doc::RefId::new(s).is_ok()),
        ("BrushId", &|s| BrushId::new(s).is_ok()),
        ("app_version", &|s| fantasymapcraft_format::Stamp::new(s, 0, 0).is_ok()),
    ];
    let schema = schema::schema();
    let mut fitted = 0;
    for (name, takes) in ids {
        let of = if name == "app_version" { &schema["$defs"]["Meta"]["properties"][name] } else { &schema["$defs"][name] };
        let pattern = of["pattern"].as_str().unwrap_or_else(|| panic!("{name}: {of}"));
        let texts = ["", "a", "Ab.c-d_9", "names.town", "a b", "é", "~!", "0123456789abcdefABCDEF0123456789", "0123456789abcdefABCDEF012345678g"];
        for text in texts.iter().map(|t| (*t).to_owned()).chain([31, 32, 33, 64, 65].map(|n| "a".repeat(n))) {
            assert_eq!(matches(pattern, &text), takes(&text), "{name}: {text:?}");
            fitted += u32::from(takes(&text));
        }
    }
    assert!(fitted > 10, "{fitted}");
}

/// Every place of `value`, as JSON pointers: once for each place in the schema, a list's items being one place, told apart by
/// what they hold.
fn places(value: &Value, at: &str, shape: &str, seen: &mut std::collections::BTreeSet<String>, out: &mut Vec<String>) {
    let shape = match value {
        Value::Object(o) => format!("{shape}{:?}", o.keys().collect::<Vec<_>>()),
        other => format!("{shape}{}", kind(other)),
    };
    if seen.insert(shape.clone()) {
        out.push(at.to_owned());
    }
    match value {
        Value::Object(o) => o.iter().for_each(|(k, v)| places(v, &format!("{at}/{k}"), &format!("{shape}/{k}"), seen, out)),
        Value::Array(a) => a.iter().enumerate().for_each(|(i, v)| places(v, &format!("{at}/{i}"), &shape, seen, out)),
        _ => {}
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "text",
        Value::Array(_) => "list",
        Value::Object(_) => "object",
    }
}

/// Each place of a map with every field and kind, changed in every way a file can be of another form: another type of value, a
/// field too many, a field too few, a name that is none, a number out of any range, a list too long or empty. What the reader
/// refuses for its form the schema refuses, and what the schema refuses the reader never takes.
#[test]
fn the_schema_and_the_reader_refuse_the_same_forms() {
    let schema = schema::schema();
    let (mut tried, mut of_the_form, mut beyond) = (0, 0, std::collections::BTreeSet::new());
    for (map, bk) in maps() {
        let whole = entries(&bundle_bytes(&map, &bk, 5));
        let document = &whole["document.json"];
        let mut all = Vec::new();
        places(document, "", "", &mut std::collections::BTreeSet::new(), &mut all);
        for place in all {
            let was = document.pointer(&place).unwrap();
            let mut changes: Vec<(String, Value)> = [json!(true), json!(1.5), json!("Zz zz"), json!([]), json!({}), json!(-1), json!(u64::MAX), json!(1e300)]
                .into_iter()
                .map(|v| (format!("{v}"), v))
                .collect();
            match was {
                Value::Object(o) => {
                    let mut more = o.clone();
                    more.insert("zz".into(), json!(0));
                    changes.push(("a field too many".into(), more.into()));
                    changes.extend(o.keys().map(|k| {
                        let mut fewer = o.clone();
                        fewer.remove(k);
                        (format!("without {k}"), fewer.into())
                    }));
                }
                Value::Array(a) if !a.is_empty() && a.len() < 4 => changes.push(("an item too many".into(), a.iter().chain([&a[0]]).cloned().collect())),
                _ => {}
            }
            for (how, value) in changes {
                let mut changed = whole.clone();
                *changed["document.json"].pointer_mut(&place).unwrap() = value;
                let fits = validate(&schema, &changed);
                let reads = serde_json::from_value::<LoadedMap>(changed["document.json"].take()).map(drop).map_err(|e| e.to_string());
                tried += 1;
                match (&fits, &reads) {
                    // Serde reads a list as an object's fields in their order, which no writer writes and the schema does not say.
                    (Err(_), Ok(())) if how == "[]" && was.is_object() => {}
                    (Err(why), Ok(())) => panic!("{place}, {how}: read, and the schema refuses it: {why}"),
                    (Ok(()), Err(why)) => {
                        let form = ["unknown field", "missing field", "invalid type", "unknown variant", "invalid length"].iter().any(|f| why.starts_with(f));
                        assert!(!form, "{place}, {how}: fits, and is refused for its form: {why}");
                        beyond.insert(why.split(|c: char| c.is_ascii_digit()).next().unwrap_or_default().to_owned());
                    }
                    (Err(_), Err(_)) => of_the_form += 1,
                    (Ok(()), Ok(())) => {}
                }
            }
        }
    }
    println!("{tried} changes, {of_the_form} refused by both; beyond the schema: {beyond:#?}");
    assert!(of_the_form > 1000, "{of_the_form} of {tried}");
}

/// So of `meta.json`, which the whole file's reader reads.
#[test]
fn the_schema_and_the_reader_refuse_the_same_summaries() {
    let schema = schema::schema();
    let (map, bk) = maps().swap_remove(1);
    let file = bundle_bytes(&map, &bk, 5);
    let whole = entries(&file);
    let read = |meta: &Value| {
        let old = zip::read(&file, &BundleLimits::default()).unwrap();
        let text = meta.to_string();
        let new = [old[0].clone(), zip::Entry::stored("meta.json", text.as_bytes()), old[2].clone()];
        let bytes = zip::write(&new, &BundleLimits::default()).unwrap();
        fantasymapcraft_format::bundle::read(&bytes, &BundleLimits::default(), fantasymapcraft_format::Build::Development, &mut Bookkeeping::default())
            .map(drop)
    };
    let meta = whole["meta.json"].as_object().unwrap();
    let mut refused = 0;
    for key in meta.keys().map(String::as_str).chain(["zz", "uses"]) {
        for value in
            [json!(null), json!(true), json!(-1), json!(0), json!(9), json!("Zz é"), json!([]), json!({}), json!([{ "id": "Zz", "name": "", "since": "x" }])]
        {
            let mut changed = meta.clone();
            // Null for a field left out.
            if value.is_null() {
                drop(changed.remove(key))
            } else {
                drop(changed.insert(key.into(), value.clone()))
            }
            let mut both = whole.clone();
            both["meta.json"] = changed.clone().into();
            if validate(&schema, &both).is_err() {
                refused += 1;
                assert!(read(&changed.into()).is_err(), "{key}, {value}: read, and the schema refuses it");
            }
        }
    }
    assert!(refused > 60, "{refused}");
}

/// The list in the specification of what the schema cannot say is right: each of these fits, and is refused.
#[test]
fn what_the_schema_cannot_say_the_reader_does() {
    let schema = schema::schema();
    let (map, bk) = maps().swap_remove(0);
    let whole = entries(&bundle_bytes(&map, &bk, 5));
    let land = |d: &Value| {
        let objects = d["objects"].as_array().unwrap();
        objects.iter().position(|o| o["content"]["payload"].pointer("/painted/painted/outline/region/0").is_some()).unwrap()
    };
    type Change<'a> = (&'a str, &'a dyn Fn(&mut Value));
    let changes: [Change<'_>; 6] = [
        ("a ring that starts elsewhere", &|d| {
            let at = land(d);
            let ring = d["objects"][at].pointer_mut("/content/payload/painted/painted/outline/region/0/outer").unwrap();
            ring.as_array_mut().unwrap().rotate_left(1);
        }),
        ("an id twice", &|d| d["objects"][1]["id"] = d["objects"][0]["id"].clone()),
        ("an object in no layer", &|d| d["objects"][0]["layer"] = json!(1u64 << 40)),
        ("core layers in another order", &|d| d["layers"].as_array_mut().unwrap().reverse()),
        ("a look's pack that the map does not list", &|d| d["packs"] = json!([])),
        ("an area with nothing in it", &|d| d["meta"]["extent"] = json!([0, 0, 0, 0])),
    ];
    for (what, change) in changes {
        let mut changed = whole.clone();
        change(&mut changed["document.json"]);
        assert_eq!(validate(&schema, &changed), Ok(()), "{what}");
        assert!(serde_json::from_value::<LoadedMap>(changed["document.json"].take()).is_err(), "{what}");
    }
}
