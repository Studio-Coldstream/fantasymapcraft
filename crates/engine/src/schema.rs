//! Validation of parameters against the JSON Schema a spec advertises, before serde reads them.
//!
//! Serde alone is not schema validation: a derived struct also reads a JSON array, so `[]` would
//! pass for an object schema. Every parameter value is therefore checked against its type's
//! generated schema first, for the keywords that schema uses, and only then read by serde and
//! checked by [`crate::ParamType::check`].
//!
//! The validator knows a fixed set of keywords ([`supported`]); registration refuses a schema that
//! uses any other, so no spec can advertise a constraint that is not enforced. Annotations
//! (`title`, `description`, `default`, `$schema`) are ignored. `format` is enforced for the
//! formats schemars writes for Rust numbers. Recursion is bounded by the value's nesting
//! (callers check it first; refused here past [`crate::MAX_PARAM_DEPTH`]) and by a cap on `$ref`
//! hops.

use serde_json::{Map, Value};

use crate::error::echo;
use crate::tool::MAX_PARAM_DEPTH;

/// The most `$ref` hops on one path through a schema.
const MAX_REF_HOPS: u32 = 64;

/// The most bytes of names a refusal tells: a detail is cut at [`crate::error::MAX_ECHO`], with where it was wrong before them.
const MAX_TOLD: usize = 120;

/// The most schemas and words read to find the names a refusal tells.
const MAX_READ: usize = 256;

/// Keywords the validator enforces or may ignore.
const KEYWORDS: &[&str] = &[
    // Annotations.
    "$schema",
    "title",
    "description",
    "default",
    "$defs",
    // Enforced.
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "prefixItems",
    "minItems",
    "maxItems",
    "enum",
    "const",
    "anyOf",
    "oneOf",
    "$ref",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "minLength",
    "maxLength",
    "format",
];

/// Formats the validator enforces.
const FORMATS: &[&str] = &["uint8", "uint16", "uint32", "uint64", "int8", "int16", "int32", "int64", "double", "float"];

/// The types a `type` keyword may name.
const TYPES: &[&str] = &["null", "boolean", "integer", "number", "string", "array", "object"];

/// Whether `schema` uses only keywords and formats [`validate`] enforces, each in the shape the
/// validator reads (a malformed keyword would otherwise be skipped silently), and every `$ref`
/// points into its own `$defs`. Checked at registration.
pub fn supported(schema: &Value) -> bool {
    let is_schema = |v: &Value| v.is_boolean() || v.is_object();
    let is_type = |v: &Value| v.as_str().is_some_and(|t| TYPES.contains(&t));
    let mut stack = vec![schema];
    while let Some(s) = stack.pop() {
        let o = match s {
            Value::Bool(_) => continue,
            Value::Object(o) => o,
            _ => return false,
        };
        for (k, v) in o {
            let ok = match k.as_str() {
                "$schema" | "title" | "description" => v.is_string(),
                "default" | "const" => true,
                "enum" => v.is_array(),
                "type" => is_type(v) || v.as_array().is_some_and(|ts| !ts.is_empty() && ts.iter().all(is_type)),
                "properties" | "$defs" => match v.as_object() {
                    Some(m) if m.values().all(is_schema) => {
                        stack.extend(m.values());
                        true
                    }
                    _ => false,
                },
                "items" | "additionalProperties" if is_schema(v) => {
                    stack.push(v);
                    true
                }
                "prefixItems" | "anyOf" | "oneOf" => match v.as_array() {
                    Some(a) if !a.is_empty() && a.iter().all(is_schema) => {
                        stack.extend(a);
                        true
                    }
                    _ => false,
                },
                "required" => v.as_array().is_some_and(|r| r.iter().all(Value::is_string)),
                "minItems" | "maxItems" | "minLength" | "maxLength" => v.is_u64(),
                "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" => v.is_number(),
                "format" => v.as_str().is_some_and(|f| FORMATS.contains(&f)),
                "$ref" => v.as_str().and_then(|r| r.strip_prefix("#/$defs/")).is_some_and(|name| schema.get("$defs").and_then(|d| d.get(name)).is_some()),
                _ => false,
            };
            if !ok || !KEYWORDS.contains(&k.as_str()) {
                return false;
            }
        }
    }
    true
}

/// `Err` with the path and what is wrong, for the first place `value` does not fit `schema`.
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    let mut path = String::new();
    check(schema, schema, value, &mut path, 0, 0)
}

fn fail(path: &str, what: &str) -> Result<(), String> {
    let at = if path.is_empty() { "the request".to_owned() } else { format!("`{}`", echo(path)) };
    Err(format!("{at} {what}"))
}

fn type_of(v: &Value) -> &'static str {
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

fn type_matches(ty: &str, v: &Value) -> bool {
    let actual = type_of(v);
    ty == actual || (ty == "number" && actual == "integer")
}

/// The number as an exact integer if it is one, else as a float.
enum Num {
    Int(i128),
    Float(f64),
}

fn num(v: &Value) -> Option<Num> {
    let n = v.as_number()?;
    if let Some(i) = n.as_i64() {
        Some(Num::Int(i.into()))
    } else if let Some(u) = n.as_u64() {
        Some(Num::Int(u.into()))
    } else {
        n.as_f64().map(Num::Float)
    }
}

/// `a < b` for the value and a bound read from the schema.
fn less(a: &Num, b: &Num) -> bool {
    match (a, b) {
        (Num::Int(a), Num::Int(b)) => a < b,
        (Num::Int(a), Num::Float(b)) => (*a as f64) < *b,
        (Num::Float(a), Num::Int(b)) => *a < (*b as f64),
        (Num::Float(a), Num::Float(b)) => a < b,
    }
}

fn format_ok(format: &str, v: &Value) -> bool {
    let int_in = |lo: i128, hi: i128| matches!(num(v), Some(Num::Int(i)) if (lo..=hi).contains(&i));
    match format {
        "uint8" => int_in(0, u8::MAX.into()),
        "uint16" => int_in(0, u16::MAX.into()),
        "uint32" => int_in(0, u32::MAX.into()),
        "uint64" => int_in(0, u64::MAX.into()),
        "int8" => int_in(i8::MIN.into(), i8::MAX.into()),
        "int16" => int_in(i16::MIN.into(), i16::MAX.into()),
        "int32" => int_in(i32::MIN.into(), i32::MAX.into()),
        "int64" => int_in(i64::MIN.into(), i64::MAX.into()),
        "float" => v.as_f64().is_some_and(|x| x.is_finite() && x.abs() <= f64::from(f32::MAX)),
        "double" => v.as_f64().is_some_and(f64::is_finite),
        // `supported` admits no other format.
        _ => false,
    }
}

/// Whether `schema` is the branch of a value left out.
fn is_null(schema: &Value) -> bool {
    schema.get("type").and_then(Value::as_str) == Some("null")
}

/// The words `schema` allows, when words are all it allows (beside null): to be told to who wrote another. `None` too
/// when more than one constraint would have to be read together, a word is there twice (which `oneOf` refuses), or
/// there are more than [`MAX_READ`] schemas and words to read.
fn names<'a>(schema: &'a Value, root: &'a Value) -> Option<Vec<&'a str>> {
    let (mut stack, mut all, mut left) = (vec![schema], Vec::new(), MAX_READ);
    while let Some(s) = stack.pop() {
        let mut limit = None;
        for (k, v) in s.as_object()? {
            match k.as_str() {
                "title" | "description" | "default" | "$schema" | "$defs" => {}
                "type" if type_allows_words(v) => {}
                _ if limit.is_none() => limit = Some((k.as_str(), v)),
                _ => return None,
            }
        }
        let (key, v) = limit?;
        left = left.checked_sub(v.as_array().map_or(1, Vec::len))?;
        match (key, v) {
            ("$ref", Value::String(r)) => stack.push(root.get("$defs")?.get(r.strip_prefix("#/$defs/")?)?),
            ("const", Value::String(c)) => all.push(c.as_str()),
            ("enum", Value::Array(e)) => {
                for v in e.iter().filter(|v| !v.is_null()) {
                    all.push(v.as_str()?);
                }
            }
            ("anyOf" | "oneOf", Value::Array(b)) => stack.extend(b.iter().rev().filter(|b| !is_null(b))),
            _ => return None,
        }
    }
    let once: std::collections::BTreeSet<&str> = all.iter().copied().collect();
    (once.len() == all.len()).then_some(all)
}

fn type_allows_words(t: &Value) -> bool {
    let word = |t: &Value| t.as_str() == Some("string");
    word(t) || t.as_array().is_some_and(|ts| ts.iter().any(word))
}

/// The forms among `branches` that are an object of one named field (`{"point": …}`), each by that name.
fn forms<'a>(branches: &'a [Value], root: &'a Value) -> Vec<(&'a str, &'a Value)> {
    let form = |b: &'a Value| {
        let of = match b.get("$ref").and_then(Value::as_str) {
            Some(r) => root.get("$defs")?.get(r.strip_prefix("#/$defs/")?)?,
            None => b,
        };
        let mut fields = of.get("properties")?.as_object()?.keys();
        let (name, None) = (fields.next()?, fields.next()) else { return None };
        (of.get("required")? == &serde_json::json!([name])).then_some((name.as_str(), b))
    };
    branches.iter().take(MAX_READ).filter_map(form).collect()
}

/// `branches` as a refusal names them, when some are such forms and the others words; `None` when one is anything else, or is there twice.
fn told_forms(branches: &[Value], root: &Value) -> Option<Vec<String>> {
    let forms = forms(branches, root);
    if forms.is_empty() {
        return None;
    }
    let mut told = Vec::new();
    for b in branches.iter().take(MAX_READ).filter(|b| !is_null(b)) {
        match forms.iter().find(|f| std::ptr::eq(f.1, b)) {
            Some((name, _)) => told.push(format!("{{\"{name}\": …}}")),
            None => told.extend(names(b, root)?.into_iter().map(str::to_owned)),
        }
    }
    let once: std::collections::BTreeSet<&String> = told.iter().collect();
    (once.len() == told.len()).then_some(told)
}

/// `what`, and the names there are, as many as are soon read.
fn not_among<S: AsRef<str>>(what: &str, names: Option<Vec<S>>) -> String {
    let names = names.unwrap_or_default();
    let (mut told, mut n) = (String::new(), 0);
    for name in names.iter().map(AsRef::as_ref) {
        if told.len() + name.len() > MAX_TOLD {
            break;
        }
        told.push_str(if n == 0 { ": " } else { ", " });
        told.push_str(name);
        n += 1;
    }
    match names.len() - n {
        more if n > 0 && more > 0 => format!("{what}{told} and {more} more"),
        _ => format!("{what}{told}"),
    }
}

fn check(schema: &Value, root: &Value, value: &Value, path: &mut String, depth: u32, hops: u32) -> Result<(), String> {
    if depth > u32::from(MAX_PARAM_DEPTH) + 1 {
        return fail(path, "is nested too deeply");
    }
    let o = match schema {
        Value::Bool(true) => return Ok(()),
        Value::Bool(false) => return fail(path, "is not allowed"),
        Value::Object(o) => o,
        _ => return fail(path, "has a schema that cannot be checked"),
    };
    match o.get("type") {
        Some(Value::String(t)) if !type_matches(t, value) => return fail(path, &format!("must be of type {t}, not {}", type_of(value))),
        Some(Value::Array(ts)) if !ts.iter().any(|t| t.as_str().is_some_and(|t| type_matches(t, value))) => {
            return fail(path, &format!("must be one of the types {}, not {}", Value::Array(ts.clone()), type_of(value)));
        }
        _ => {}
    }
    if let Some(e) = o.get("enum").and_then(Value::as_array)
        && !e.contains(value)
    {
        return fail(path, &not_among("is not one of the allowed values", names(schema, root)));
    }
    if let Some(c) = o.get("const")
        && c != value
    {
        return fail(path, &not_among("is not the allowed value", names(schema, root)));
    }
    for (key, which) in [("anyOf", false), ("oneOf", true)] {
        if let Some(branches) = o.get(key).and_then(Value::as_array) {
            let (mut fits, mut wrong) = (0usize, Vec::new());
            // What is wrong with a value that may also be left out (null) is what the one other branch says.
            let mut only = branches.iter().filter(|b| !is_null(b));
            let only = only.next().filter(|_| only.next().is_none() && !value.is_null());
            for b in branches {
                let mut p = path.clone();
                match check(b, root, value, &mut p, depth, hops) {
                    Ok(()) => fits += 1,
                    Err(why) if only.is_some_and(|o| std::ptr::eq(o, b)) => return Err(why),
                    Err(why) => wrong.push((b, why)),
                }
            }
            if fits == 0 {
                // One that names a form is told what is wrong with it as that form.
                let mut meant = forms(branches, root).into_iter().filter(|(name, _)| value.get(*name).is_some());
                if let (Some((_, form)), None) = (meant.next(), meant.next())
                    && let Some((_, why)) = wrong.into_iter().find(|(b, _)| std::ptr::eq(*b, form))
                {
                    return Err(why);
                }
                let allowed = names(schema, root).map(|n| n.into_iter().map(str::to_owned).collect()).or_else(|| told_forms(branches, root));
                return fail(path, &not_among("does not fit any of the allowed forms", allowed));
            }
            if which && fits > 1 {
                return fail(path, "fits more than one of the allowed forms");
            }
        }
    }
    // Beside another rule, a refusal inside it is not passed on: it would tell words the other refuses.
    if let Some(r) = o.get("$ref").and_then(Value::as_str) {
        if hops >= MAX_REF_HOPS {
            return fail(path, "has a schema that refers too deeply");
        }
        let target = r.strip_prefix("#/$defs/").and_then(|name| root.get("$defs")?.get(name));
        match target {
            Some(t) => match check(t, root, value, path, depth, hops + 1) {
                Err(_) if ["enum", "const", "anyOf", "oneOf"].iter().any(|k| o.contains_key(*k)) => return fail(path, "is not one of the allowed values"),
                fits => fits?,
            },
            None => return fail(path, "has a schema that cannot be checked"),
        }
    }
    if let Some(n) = num(value) {
        if let Some(f) = o.get("format").and_then(Value::as_str)
            && !format_ok(f, value)
        {
            return fail(path, &format!("is outside the range of {f}"));
        }
        let bound = |k: &str| o.get(k).and_then(num);
        if bound("minimum").is_some_and(|m| less(&n, &m)) || bound("exclusiveMinimum").is_some_and(|m| !less(&m, &n)) {
            return fail(path, "is below the minimum");
        }
        if bound("maximum").is_some_and(|m| less(&m, &n)) || bound("exclusiveMaximum").is_some_and(|m| !less(&n, &m)) {
            return fail(path, "is above the maximum");
        }
    }
    if let Some(s) = value.as_str() {
        let chars = u64::try_from(s.chars().count()).unwrap_or(u64::MAX);
        if o.get("minLength").and_then(Value::as_u64).is_some_and(|m| chars < m) || o.get("maxLength").and_then(Value::as_u64).is_some_and(|m| chars > m) {
            return fail(path, "has a length outside the allowed range");
        }
    }
    match value {
        Value::Array(a) => array(o, root, a, path, depth, hops),
        Value::Object(m) => object(o, root, m, path, depth, hops),
        _ => Ok(()),
    }
}

fn array(o: &Map<String, Value>, root: &Value, a: &[Value], path: &mut String, depth: u32, hops: u32) -> Result<(), String> {
    let len = u64::try_from(a.len()).unwrap_or(u64::MAX);
    if o.get("minItems").and_then(Value::as_u64).is_some_and(|m| len < m) || o.get("maxItems").and_then(Value::as_u64).is_some_and(|m| len > m) {
        return fail(path, "has a number of items outside the allowed range");
    }
    let prefix = o.get("prefixItems").and_then(Value::as_array);
    for (i, item) in a.iter().enumerate() {
        let schema = prefix.and_then(|p| p.get(i)).or_else(|| o.get("items"));
        if let Some(s) = schema {
            let len = path.len();
            path.push_str(&format!("/{i}"));
            check(s, root, item, path, depth + 1, hops)?;
            path.truncate(len);
        }
    }
    Ok(())
}

/// Whether two names share a word of three letters or more.
fn alike(name: &str, given: &str) -> bool {
    let words = |s: &'_ str| s.split('_').filter(|w| w.len() > 2).map(str::to_lowercase).collect::<Vec<_>>();
    let (a, b) = (words(name), words(given));
    a.iter().any(|w| b.contains(w))
}

fn object(o: &Map<String, Value>, root: &Value, m: &Map<String, Value>, path: &mut String, depth: u32, hops: u32) -> Result<(), String> {
    let properties = o.get("properties").and_then(Value::as_object);
    // What it does not take before what it lacks: that is most often the same thing under another name.
    for k in m.keys() {
        let known = properties.and_then(|p| p.get(k));
        let schema = known.or_else(|| o.get("additionalProperties"));
        if known.is_none() && schema == Some(&Value::Bool(false)) {
            let mut known: Vec<&str> = properties.into_iter().flatten().filter(|(_, s)| **s != Value::Bool(false)).map(|(k, _)| k.as_str()).collect();
            // The name that was meant comes first, when one is like it: `mouth_width` for `width`.
            known.sort_by_key(|name| !alike(name, k));
            let (named, at) = (
                echo(&format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"))),
                if path.is_empty() { "the request".to_owned() } else { format!("`{}`", echo(path)) },
            );
            if known.is_empty() {
                return Err(format!("{at} takes no parameters, so not `{named}`"));
            }
            return Err(format!("{}, not `{named}`", not_among(&format!("{at} takes"), Some(known)).replacen(": ", " ", 1)));
        }
    }
    for r in o.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        if !m.contains_key(r) {
            return fail(path, &format!("needs `{r}`"));
        }
    }
    for (k, v) in m {
        if let Some(s) = properties.and_then(|p| p.get(k)).or_else(|| o.get("additionalProperties")) {
            let len = path.len();
            path.push('/');
            path.push_str(&k.replace('~', "~0").replace('/', "~1"));
            check(s, root, v, path, depth + 1, hops)?;
            path.truncate(len);
        }
    }
    Ok(())
}
