//! What the written schema of a map file (`docs/map-format.schema.json`) has, taken one by one, and which of it a set of map files shows: every
//! field, filled in, left out where it may be, and said though it is what a field left out stands for; every name of a choice; both of yes and
//! no; the least and the greatest of every number, text and list; and every version of a recipe or a brush that this program draws. The golden
//! maps ([`crate::golden`]) must show it, so that what is added to the format before a version is final is not forgotten in them, and a bound that is
//! drawn closer later is noticed.
//!
//! It is no proof that every map is read: what goes with what, in which order things may stand, and the values between the ends are not
//! asked. The great golden maps have many of those; docs/map-format.md §5.6 lists the rules.

use std::borrow::Cow;
use std::collections::BTreeSet;

use serde_json::{Value, json};

/// The schema, walked with values or without.
pub struct Coverage<'a> {
    schema: &'a Value,
    /// Every brush that this program's packs have, by its name and version.
    brushes: Vec<String>,
    /// What the files so far have.
    seen: BTreeSet<String>,
}

/// One place in a map file: what stands there, or a field that is left out.
pub struct Spot<'a> {
    /// What it goes by in the schema, as [`Coverage::all`] names it.
    pub at: &'a str,
    /// What kind of thing is there, by the name its limits go by.
    pub kind: &'a str,
    /// Its part of the schema.
    pub node: &'a Value,
    /// Where it is in the file.
    pub pointer: &'a str,
    pub value: Option<&'a Value>,
    /// Whether it is told of as a field of what has it, and not as what it is.
    pub field: bool,
}

/// The two ends of what a number, a text or a list may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Least,
    Greatest,
}

impl End {
    /// How [`Coverage::all`] names what `at` is there.
    pub fn of(self, at: &str, limit: &Limit) -> String {
        let n = match limit {
            Limit::Number(n) => n.to_string(),
            Limit::Text(n) | Limit::List(n) => n.to_string(),
        };
        format!("{at} at its {}, {n}", if self == End::Least { "least" } else { "greatest" })
    }
}

/// What may not be passed: a number, or how long a text or a list is.
#[derive(Clone, Debug)]
pub enum Limit {
    Number(Value),
    Text(usize),
    List(usize),
}

impl Limit {
    fn is(&self, value: &Value) -> bool {
        match self {
            Limit::Number(n) => same(n, value),
            Limit::Text(n) => value.as_str().is_some_and(|t| t.len() == *n),
            Limit::List(n) => value.as_array().is_some_and(|a| a.len() == *n),
        }
    }
}

/// What the schema cannot say as closely as the program reads it (docs/map-format.md §4): the greatest length of a text.
const CLOSER: [(&str, usize); 5] = [("MapDistance.unit", 24), ("OwnColour.name", 32), ("Label.text", 200), ("TitleBox.text", 120), ("TitleBox.subtitle", 120)];

/// Where `node`, which goes by `at`, ends; none where it has no such end.
pub fn limit(at: &str, node: &Value, end: End) -> Vec<Limit> {
    let least = end == End::Least;
    let number = |n: &Value| n.get(if least { "minimum" } else { "maximum" }).cloned();
    // A list that is always as long has no ends, and an empty one is what stands for a list left out.
    if node["type"] == "array" && node["minItems"] != node["maxItems"] {
        let n = node.get(if least { "minItems" } else { "maxItems" }).and_then(Value::as_u64);
        return n.into_iter().filter_map(|n| usize::try_from(n).ok()).map(Limit::List).collect();
    }
    if node["type"] == "string" {
        let n = node.get(if least { "minLength" } else { "maxLength" }).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
        // A name from a pack or of a program: from one character to 64.
        let named = node["pattern"].as_str().is_some_and(|p| p.ends_with("{1,64}$")).then_some(if least { 1 } else { 64 });
        let closer = CLOSER.iter().find(|(of, _)| !least && *of == at).map(|(_, n)| *n);
        return closer.or(n).or(named).into_iter().map(Limit::Text).collect();
    }
    // A choice of numbers: 0, which is told of as the least, or from here to there.
    let several = node["anyOf"].as_array().into_iter().flatten().filter(|n| least || n["minimum"] != n["maximum"]).filter_map(number);
    // A seed or a digest ends where 64 bits do; an id that is counted, halfway. (Those of a wall plan end with their `next_…`.)
    let whole = (!least && node["format"] == "uint64" && node.get("maximum").is_none() && !at.starts_with("Plan"))
        .then(|| json!(if at == "ObjectId" || at == "LayerId" { u64::MAX >> 1 } else { u64::MAX }));
    number(node).or(whole).into_iter().chain(several).map(Limit::Number).collect()
}

/// How [`Coverage::all`] names a field that says what is so without it.
pub fn said(field: &str) -> String {
    format!("{field} said though usual")
}

/// Whether two values say the same, a number as a number, however it is written.
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_array(), b.as_array()) {
        (Some(a), Some(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        _ => a == b || a.is_number() && a.as_f64() == b.as_f64(),
    }
}

/// The fields whose usual value only the text of docs/map-format.md says: a number, a turn, a way moved.
fn usual_number(field: &str) -> Option<Value> {
    Some(match field {
        "FillArea.bank_mu" => json!(0.15),
        "LabelOverrides.rotation" | "Surface.softness" => json!(0),
        "LabelOverrides.size_scale"
        | "Layer.size_multiplier"
        | "MapSettings.map_scale"
        | "Overrides.roughness"
        | "Overrides.size_scale"
        | "RoadBridges.size" => {
            json!(1.0)
        }
        "Layer.opacity" => json!(100),
        "Overrides.moved" | "Tips.moved" => json!([0, 0]),
        _ => return None,
    })
}

/// What `field`, of the kind `node`, stands for when it is left out, where a file may say it too. Where one may not (a title of size 1), and where a
/// thing left out is not there at all, there is none.
pub fn usual(field: &str, node: &Value) -> Option<Value> {
    let empty = || match node["type"].as_str()? {
        // A look or bridges that nothing is said of are refused.
        _ if ["Document.map_look", "Line.bridges"].contains(&field) => None,
        "boolean" => choices(node).contains(&json!(false)).then_some(json!(false)),
        "array" => node.get("minItems").is_none().then(|| json!([])),
        "object" => node.get("required").is_none().then(|| json!({})),
        _ => None,
    };
    node.get("default").cloned().or_else(|| usual_number(field)).or_else(empty)
}

/// The fields that name the version of a way to work something out, with the versions there are.
fn versions(at: &str) -> Option<std::ops::RangeInclusive<u32>> {
    Some(match at {
        "FillArea.recipe_version" => 1..=fantasymapcraft_doc::object::FILL_RECIPES,
        "LineShape.river.river.recipe_version" => 1..=fantasymapcraft_lines::RECIPE_VERSION,
        "PaperSheet.recipe_version" => 1..=fantasymapcraft_paper::RECIPE.version,
        "Ribbon.hand_version" => 1..=fantasymapcraft_stroke::HAND_VERSION,
        _ => return None,
    })
}

impl<'a> Coverage<'a> {
    pub fn new(schema: &'a Value) -> Result<Coverage<'a>, String> {
        let packs = fantasymapcraft_tools::packs::host_packs().map_err(|e| format!("{e:?}"))?;
        let brushes = packs.iter().flat_map(|p| p.brushes()).map(|b| brush(b.id.as_str(), b.version)).collect();
        Ok(Coverage { schema, brushes, seen: BTreeSet::new() })
    }

    /// `node`, or what it refers to, with the name it goes by: its own in the schema's `$defs`, else `at`.
    fn resolved(&self, node: &'a Value, at: &str) -> (&'a Value, String, bool) {
        let Some(name) = node["$ref"].as_str().and_then(|r| r.strip_prefix("#/$defs/")) else { return (node, at.to_owned(), false) };
        let (node, at, _) = self.resolved(&self.schema["$defs"][name], name);
        (node, at, true)
    }

    /// Everything the schema has, by a name for each: `Frame.corners`, `Frame.corners left out`, `Align = centre`, `Layer.opacity said
    /// though usual`, `Layer.opacity at its greatest, 100`.
    pub fn all(&self) -> BTreeSet<String> {
        let (mut out, mut walked) = (BTreeSet::new(), BTreeSet::new());
        self.list(self.schema, "file", &mut out, &mut walked);
        out
    }

    fn list(&self, node: &'a Value, at: &str, out: &mut BTreeSet<String>, walked: &mut BTreeSet<String>) {
        let (node, at, named) = self.resolved(node, at);
        if named && !walked.insert(at.clone()) {
            return;
        }
        for (field, of) in node["properties"].as_object().into_iter().flatten() {
            let name = format!("{at}.{field}");
            if !requires(node, field) {
                out.insert(format!("{name} left out"));
                out.extend(usual(&name, &plain(of, self.resolved(of, &name).0)).map(|_| said(&name)));
            }
            self.list(of, &name, out, walked);
            out.insert(name);
        }
        for (key, branch) in branches(node) {
            // The names of a choice are told by themselves.
            if !key.is_empty() {
                out.insert(format!("{at}: {key}"));
            }
            self.list(branch, &joined(&at, &key), out, walked);
        }
        out.extend(choices(node).iter().map(|v| format!("{at} = {v}")));
        if at == "BrushRef" {
            out.extend(self.brushes.iter().cloned());
        }
        out.extend(versions(&at).into_iter().flatten().map(|v| format!("{at} = {v}")));
        out.extend([End::Least, End::Greatest].iter().flat_map(|end| limit(&at, node, *end).into_iter().map(|l| end.of(&at, &l))));
        if node["items"].is_object() {
            self.list(&node["items"], &format!("{at}[]"), out, walked);
        }
    }

    /// Adds what the two JSON entries of a map file have, `{"meta.json": …, "document.json": …}`, which fit the schema.
    pub fn add(&mut self, file: &Value) {
        let mut seen = std::mem::take(&mut self.seen);
        self.spots(file, &mut |spot| {
            let Some(value) = spot.value else {
                seen.insert(format!("{} left out", spot.at));
                return;
            };
            seen.insert(spot.at.to_owned());
            if spot.field && usual(spot.at, spot.node).is_some_and(|usual| same(&usual, value)) {
                seen.insert(said(spot.at));
            }
            for end in [End::Least, End::Greatest].into_iter().filter(|_| !spot.field) {
                seen.extend(limit(spot.at, spot.node, end).iter().filter(|l| l.is(value)).map(|l| end.of(spot.at, l)));
            }
            if spot.at == "BrushRef" {
                seen.insert(brush(value["id"].as_str().unwrap_or_default(), value["version"].as_u64().unwrap_or_default()));
            }
            if !choices(spot.node).is_empty() || versions(spot.at).is_some() {
                seen.insert(format!("{} = {value}", spot.at));
            }
        });
        self.seen = seen;
    }

    /// Goes through `file`, which fits the schema: each field its things have or may have, then what is in it.
    pub fn spots(&self, file: &Value, see: &mut dyn FnMut(&Spot)) {
        self.walk(self.schema, "file", "", file, see);
    }

    /// The same of a `document.json` alone.
    pub fn document(&self, document: &Value, see: &mut dyn FnMut(&Spot)) {
        self.walk(&self.schema["properties"]["document.json"], "file.document.json", "", document, see);
    }

    fn walk(&self, node: &'a Value, at: &str, pointer: &str, value: &Value, see: &mut dyn FnMut(&Spot)) {
        let (node, at, _) = self.resolved(node, at);
        see(&Spot { at: &at, kind: &at, node, pointer, value: Some(value), field: false });
        for (field, of) in node["properties"].as_object().into_iter().flatten() {
            let (name, pointer) = (format!("{at}.{field}"), format!("{pointer}/{field}"));
            let value = value.get(field);
            let (node, kind, _) = self.resolved(of, &name);
            see(&Spot { at: &name, kind: &kind, node: &plain(of, node), pointer: &pointer, value, field: true });
            if let Some(v) = value {
                self.walk(of, &name, &pointer, v, see);
            }
        }
        // An object is of the form whose one field it has, a name of the one that has it.
        let is = |branch: &Value| match value {
            Value::Object(o) => branch["required"].as_array().is_some_and(|r| r.iter().all(|f| f.as_str().is_some_and(|f| o.contains_key(f)))),
            _ => choices(branch).contains(value),
        };
        if let Some((key, branch)) = branches(node).find(|(_, branch)| is(branch)) {
            see(&Spot { at: &format!("{at}: {key}"), kind: &at, node: branch, pointer, value: Some(value), field: true });
            self.walk(branch, &joined(&at, &key), pointer, value, see);
        }
        for (i, item) in value.as_array().into_iter().flatten().enumerate().filter(|_| node["items"].is_object()) {
            self.walk(&node["items"], &format!("{at}[]"), &format!("{pointer}/{i}"), item, see);
        }
    }

    /// What the schema has and no file so far.
    pub fn missing(&self) -> Vec<String> {
        self.all().into_iter().filter(|what| !self.seen.contains(what)).collect()
    }
}

/// The schema `of` a field with what it refers to, `node`: a default is the field's own.
fn plain<'a>(of: &'a Value, node: &'a Value) -> Cow<'a, Value> {
    let Some(own) = of.get("default").filter(|_| !std::ptr::eq(of, node)) else { return Cow::Borrowed(node) };
    let mut node = node.clone();
    if let Some(node) = node.as_object_mut() {
        node.insert("default".to_owned(), own.clone());
    }
    Cow::Owned(node)
}

fn brush(id: &str, version: impl std::fmt::Display) -> String {
    format!("the brush {id} {version}")
}

/// Whether `node` requires `field`.
fn requires(node: &Value, field: &str) -> bool {
    node["required"].as_array().into_iter().flatten().any(|r| r == field)
}

/// The names `node` may be, and yes and no.
fn choices(node: &Value) -> Vec<Value> {
    let one = node.get("const").into_iter();
    let several = node["enum"].as_array().into_iter().flatten();
    let either = [true, false].map(Value::Bool);
    one.chain(several).cloned().chain(either.into_iter().filter(|_| node["type"] == "boolean" && node.get("const").is_none())).collect()
}

/// The forms `node` may have, each by the one field it has; without a name where it is a name itself.
fn branches(node: &Value) -> impl Iterator<Item = (String, &Value)> {
    let of = |key: &str| node[key].as_array().into_iter().flatten();
    // A choice of numbers alone is no form of its own.
    of("oneOf").chain(of("anyOf")).filter(|b| b.get("minimum").is_none()).map(|b| {
        let fields: Vec<&str> = b["properties"].as_object().into_iter().flat_map(|o| o.keys().map(String::as_str)).collect();
        (fields.join("|"), b)
    })
}

/// What the form `key` of `at` goes by: the choice's own name where it is but a name.
fn joined(at: &str, key: &str) -> String {
    if key.is_empty() { at.to_owned() } else { format!("{at}.{key}") }
}
