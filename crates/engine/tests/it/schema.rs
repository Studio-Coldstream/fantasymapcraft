//! Every constraint a spec's schema advertises is enforced: for each spec, inputs that break one
//! constraint of its own schema at a time, at every level, are refused by its parameter checks;
//! registration refuses schemas with keywords the validator does not enforce or cannot read; and
//! numeric formats hold at their bounds.

use fantasymapcraft_engine::schema::validate;
use fantasymapcraft_engine::{
    Area, Authority, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, ReadWriteSet, Registry, RegistryError, Status, ToolError, ToolSpec, Tx,
};
use serde_json::{Map, Value, json};

use crate::registry;

/// A parameter type with a hand-written schema, as a custom `JsonSchema` implementation could give.
macro_rules! custom {
    ($name:ident, $schema:tt) => {
        #[derive(serde::Deserialize)]
        struct $name {}

        impl schemars::JsonSchema for $name {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::json_schema!($schema)
            }
        }

        impl ParamType for $name {}
    };
}

custom!(TextMinimum, { "type": "object", "properties": { "n": { "type": "number", "minimum": "10" } } });
custom!(UnknownType, { "type": "object", "properties": { "n": { "type": "integr" } } });
custom!(RequiredNotList, { "type": "object", "required": "n" });
custom!(NegativeMinItems, { "type": "object", "properties": { "n": { "type": "array", "minItems": -1 } } });
custom!(ItemsNotSchema, { "type": "object", "properties": { "n": { "type": "array", "items": 3 } } });
custom!(UnknownFormat, { "type": "object", "properties": { "n": { "type": "string", "format": "email" } } });
custom!(UnknownKeyword, { "type": "object", "properties": { "n": { "type": "string", "pattern": "^a$" } } });
custom!(DanglingRef, { "type": "object", "properties": { "n": { "$ref": "#/$defs/Missing" } } });
custom!(Floats, { "type": "object", "properties": { "n": { "type": "number", "format": "float" } }, "additionalProperties": false });

fn spec_with(params: Params) -> ToolSpec {
    fn run(_: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
        Ok(Outcome::value(Value::Null))
    }
    ToolSpec {
        id: "map.custom",
        title: "Custom",
        summary: "A command with a hand-written schema.",
        beginner: "Custom.",
        area: Area::Map,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params,
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::none,
        run,
    }
}

#[test]
fn registration_refuses_schemas_with_malformed_or_unenforced_keywords() {
    for (name, params) in [
        ("a text minimum", Params::of::<TextMinimum>()),
        ("an unknown type", Params::of::<UnknownType>()),
        ("required as a string", Params::of::<RequiredNotList>()),
        ("a negative minItems", Params::of::<NegativeMinItems>()),
        ("items that are not a schema", Params::of::<ItemsNotSchema>()),
        ("an unknown format", Params::of::<UnknownFormat>()),
        ("an unenforced keyword", Params::of::<UnknownKeyword>()),
        ("a dangling $ref", Params::of::<DanglingRef>()),
    ] {
        let mut r = Registry::new();
        assert!(matches!(r.register(Area::Map, &[spec_with(params)]), Err(RegistryError::BadSchema { .. })), "{name} was registered");
    }
    // A well-formed schema with a format the validator enforces registers, and the format holds.
    let mut r = Registry::new();
    r.register(Area::Map, &[spec_with(Params::of::<Floats>())]).unwrap();
    let floats = r.get("map.custom").unwrap();
    assert!(floats.params.check(&json!({ "n": 3.0e38 })).is_ok());
    assert!(floats.params.check(&json!({ "n": 1e100 })).is_err(), "past the f32 range");
}

#[test]
fn numeric_formats_hold_at_their_bounds() {
    let at = |format: &str, v: Value| validate(&json!({ "type": "number", "format": format }), &v).is_ok();
    let int = |n: i128| u64::try_from(n).map(Value::from).or_else(|_| i64::try_from(n).map(Value::from)).unwrap_or_else(|_| json!(n as f64));
    for (format, lo, hi) in [
        ("uint8", 0i128, 255i128),
        ("uint16", 0, 65_535),
        ("uint32", 0, u32::MAX.into()),
        ("uint64", 0, u64::MAX.into()),
        ("int8", -128, 127),
        ("int16", i16::MIN.into(), i16::MAX.into()),
        ("int32", i32::MIN.into(), i32::MAX.into()),
        ("int64", i64::MIN.into(), i64::MAX.into()),
    ] {
        assert!(at(format, int(lo)) && at(format, int(hi)), "{format}: its bounds are inside");
        assert!(!at(format, int(lo - 1)) && !at(format, int(hi + 1)), "{format}: past its bounds is outside");
        assert!(!at(format, json!(0.5)), "{format}: not an integer");
    }
    assert!(at("float", json!(f64::from(f32::MAX))) && !at("float", json!(f64::from(f32::MAX) * 2.0)));
    assert!(at("float", json!(-1.5)) && !at("float", json!(-1e39)));
    assert!(at("double", json!(f64::MAX)) && at("double", json!(-0.5)));
}

fn resolve<'a>(schema: &'a Value, root: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
        Some(name) => &root["$defs"][name],
        None => schema,
    }
}

/// The non-null branches of `schema` (an `anyOf`, or itself).
fn branches<'a>(schema: &'a Value, root: &'a Value) -> Vec<&'a Value> {
    let schema = resolve(schema, root);
    match schema.get("anyOf").and_then(Value::as_array) {
        Some(b) => b.iter().map(|s| resolve(s, root)).filter(|s| s.get("type") != Some(&json!("null"))).collect(),
        None => vec![schema],
    }
}

fn types(schema: &Value) -> Vec<&str> {
    match schema.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    }
}

/// A smallest value that fits `schema` (not necessarily the spec's own checks).
fn valid(schema: &Value, root: &Value) -> Value {
    let Some(&schema) = branches(schema, root).first() else { return Value::Null };
    if schema == &Value::Bool(true) {
        return json!(0);
    }
    if let Some(first) = schema.get("enum").and_then(Value::as_array).and_then(|e| e.first()) {
        return first.clone();
    }
    let min = |k: &str| schema.get(k).and_then(Value::as_u64).unwrap_or(0);
    match types(schema).into_iter().find(|t| *t != "null").unwrap_or("null") {
        "object" => {
            let mut out = Map::new();
            for r in schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                out.insert(r.to_owned(), valid(&schema["properties"][r], root));
            }
            Value::Object(out)
        }
        "array" => (0..min("minItems")).map(|_| valid(schema.get("items").unwrap_or(&Value::Bool(true)), root)).collect(),
        "integer" => json!(min("minimum")),
        "number" => json!(0.5),
        "string" => json!("s"),
        "boolean" => json!(false),
        _ => Value::Null,
    }
}

/// A value of a type `schema` does not allow.
fn wrong_type(schema: &Value) -> Option<Value> {
    let ts = types(schema);
    if ts.is_empty() {
        return None;
    }
    [json!([]), json!({}), json!("x"), json!(true), json!(0.5)].into_iter().find(|v| {
        let t = match v {
            Value::Array(_) => "array",
            Value::Object(_) => "object",
            Value::String(_) => "string",
            Value::Bool(_) => "boolean",
            _ => "number",
        };
        !ts.contains(&t)
    })
}

/// Values of `schema`'s position that each break exactly one of its constraints, with `base` (a
/// valid value) as the starting point; nested positions are broken through their parent.
fn violations(schema: &Value, root: &Value, base: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let resolved = resolve(schema, root);
    let all = branches(schema, root);
    // A type no branch allows.
    if let Some(w) = wrong_type(resolved).or_else(|| all.first().and_then(|s| wrong_type(s)))
        && all.iter().all(|s| !types(s).contains(&type_name(&w)))
        && !types(resolved).contains(&type_name(&w))
    {
        out.push(w);
    }
    let Some(&s) = all.first() else { return out };
    if s.get("enum").is_some() {
        out.push(json!("surely-not-a-member"));
    }
    if let Some(m) = s.get("minimum").and_then(Value::as_i64) {
        out.push(json!(m - 1));
    }
    if let Some(m) = s.get("maximum").and_then(Value::as_i64) {
        out.push(json!(m + 1));
    }
    match s.get("format").and_then(Value::as_str) {
        Some("uint32") => out.push(json!(1u64 << 32)),
        Some("uint64") => out.push(json!(-1)),
        _ => {}
    }
    match base {
        Value::Array(items) => {
            let item = s.get("items").unwrap_or(&Value::Bool(true));
            let one = valid(item, root);
            if let Some(min) = s.get("minItems").and_then(Value::as_u64).filter(|m| *m > 0) {
                out.push(Value::Array(vec![one.clone(); min as usize - 1]));
            }
            if let Some(max) = s.get("maxItems").and_then(Value::as_u64) {
                out.push(Value::Array(vec![one.clone(); max as usize + 1]));
            }
            // Break the items: through a one-item array when the base has none.
            let items =
                if items.is_empty() { vec![one.clone(); s.get("minItems").and_then(Value::as_u64).unwrap_or(0).max(1) as usize] } else { items.clone() };
            if s.get("maxItems").and_then(Value::as_u64).is_none_or(|m| items.len() as u64 <= m) {
                for v in violations(item, root, &items[0]) {
                    let mut a = items.clone();
                    a[0] = v;
                    out.push(Value::Array(a));
                }
            }
        }
        Value::Object(m) => {
            for r in s.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                let mut o = m.clone();
                o.remove(r);
                out.push(Value::Object(o));
            }
            if s.get("additionalProperties") == Some(&Value::Bool(false)) {
                let mut o = m.clone();
                o.insert("surely_not_a_parameter".into(), json!(1));
                out.push(Value::Object(o));
            }
            for (name, prop) in s.get("properties").and_then(Value::as_object).into_iter().flatten() {
                let here = m.get(name).filter(|v| !v.is_null()).cloned().unwrap_or_else(|| valid(prop, root));
                for v in violations(prop, root, &here) {
                    let mut o = m.clone();
                    o.insert(name.clone(), v);
                    out.push(Value::Object(o));
                }
            }
        }
        _ => {}
    }
    out
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[test]
fn every_constraint_of_every_schema_is_enforced() {
    let r = registry();
    for spec in r.all() {
        let schema = serde_json::to_value(spec.params.schema()).unwrap();
        let base = valid(&schema, &schema);
        assert!(validate(&schema, &base).is_ok(), "{}: the generated base {base} does not fit the schema", spec.id);
        let cases = violations(&schema, &schema, &base);
        assert!(!cases.is_empty(), "{}", spec.id);
        for case in cases {
            assert!(validate(&schema, &case).is_err(), "{}: {case} breaks the schema but the validator takes it", spec.id);
            assert!(spec.params.check(&case).is_err(), "{}: {case} breaks the schema but the checks take it", spec.id);
        }
    }
}

/// Who sends a wrong word or parameter, a person or an agent, is told which there are; one that may be left out is told
/// what is wrong with it, not that no form fits.
#[test]
fn a_refusal_says_what_would_do() {
    let schema = json!({
        "$defs": { "Shape": { "oneOf": [{ "enum": ["square"] }, { "const": "a4", "description": "A4 paper." }] } },
        "type": "object",
        "properties": {
            "kind": { "enum": ["world", "city"] },
            "shape": { "anyOf": [{ "$ref": "#/$defs/Shape" }, { "type": "null" }] },
            "at": { "anyOf": [{ "type": "object", "properties": { "x": { "type": "number" } }, "required": ["x"] }, { "type": "null" }] },
            "gone": false,
            "both": { "$ref": "#/$defs/Shape", "enum": ["a4", "letter"] },
            "place": { "oneOf": [
                { "type": "object", "properties": { "point": { "type": "array" } }, "required": ["point"], "additionalProperties": false },
                { "type": "object", "properties": { "along": { "type": "object" } }, "required": ["along"], "additionalProperties": false },
                { "const": "free" },
            ] },
            "twice": { "oneOf": [{ "enum": ["a", "b"] }, { "enum": ["b"] }] },
            "one": { "enum": (0..99).map(|n| format!("name-{n}")).collect::<Vec<_>>() }
        },
        "additionalProperties": false
    });
    let why = |v: Value| validate(&schema, &v).unwrap_err();
    for (sent, told) in [
        (json!({ "kind": "town" }), ["`/kind`", "world, city"]),
        (json!({ "shape": "round" }), ["`/shape`", "square, a4"]),
        (json!({ "at": { "y": 1 } }), ["`/at`", "needs `x`"]),
        (json!({ "at": { "x": "1" } }), ["`/at/x`", "number"]),
        (json!({ "sort": 1 }), ["`/sort`", "kind"]),
        (json!({ "place": [1, 2] }), ["`/place`", "{\"point\": …}, {\"along\": …}, free"]),
        (json!({ "place": { "along": 7 } }), ["`/place/along`", "of type object"]),
    ] {
        let why = why(sent.clone());
        assert!(told.iter().all(|t| why.contains(t)), "{sent}: {why}");
    }
    assert!(!why(json!({ "gone": 1 })).contains("known"), "a parameter that is there and never allowed");
    for (sent, refused) in [
        (json!({ "both": "square" }), "square"),
        (json!({ "both": "round" }), "square"),
        (json!({ "both": "letter" }), "square"),
        (json!({ "twice": "c" }), "b"),
    ] {
        assert!(!why(sent.clone()).contains(&format!(" {refused}")), "{sent}: a word that would be refused is not told");
    }
    let long = why(json!({ "one": "x" }));
    assert!(long.contains("name-0, name-1") && long.ends_with("more") && long.len() < fantasymapcraft_engine::MAX_ECHO, "{long}");
}

#[test]
fn arrays_are_not_objects() {
    let r = registry();
    for spec in r.all() {
        assert!(spec.params.check(&json!([])).is_err(), "{} takes [] for its parameter object", spec.id);
    }
    let preview = r.get("render.preview").unwrap();
    assert!(preview.params.check(&json!({ "area": [0, 0, 10, 10], "max_side": 32 })).is_err(), "an array for the area object");
    assert!(preview.params.check(&json!({ "area": { "x0": 0, "y0": 0, "x1": 10, "y1": 10 }, "max_side": 32 })).is_ok());
}

/// A parameter that is not there is answered with those there are, the one it is like first.
#[test]
fn an_unknown_parameter_is_answered_with_the_known_ones_the_likest_first() {
    let schema = json!({
        "type": "object",
        "properties": { "over_all": { "type": "boolean" }, "preset": { "type": "object", "properties": { "amplitude": {}, "mouth_width": {}, "taper": {} }, "additionalProperties": false } },
        "additionalProperties": false,
    });
    let why = |v: Value| validate(&schema, &v).unwrap_err();
    let place = why(json!({ "place": "over" }));
    assert!(place.find("over_all") < place.find("/place"), "{place}");
    let width = why(json!({ "preset": { "width": 9 } }));
    assert!(width.find("mouth_width") < width.find("amplitude") && width.ends_with("not `/preset/width`"), "{width}");
}
