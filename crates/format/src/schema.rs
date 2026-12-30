//! The written schema of a map: what `meta.json` and `document.json` hold, as a JSON Schema (2020-12), made from the types that
//! read them. `docs/map-format.schema.json` is this, and a test keeps it so; what a schema cannot say is listed in
//! `docs/map-format.md` (§5.6).
//!
//! The texts are the types' own documentation, without what only a reader of the code needs: links, the parentheses that name a
//! decision or a plan, sentences about how the code reads and keeps a value ([`OF_THE_CODE`]), and the names of limits, which are
//! given as their numbers.

use std::collections::BTreeMap;

use fantasymapcraft_brush_model as brush;
use fantasymapcraft_doc::{self as doc, LoadedMap};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use crate::bundle::MetaJson;

/// The two JSON entries of a map file, by their names in the archive.
#[derive(JsonSchema)]
#[schemars(deny_unknown_fields)]
struct MapFile {
    /// What the file is and which programs may read it.
    #[schemars(rename = "meta.json")]
    _meta: MetaJson,
    /// The map.
    #[schemars(rename = "document.json")]
    _document: LoadedMap,
}

/// What only sentences about the code say: how a value is read, kept, compared or named there.
const OF_THE_CODE: &[&str] = &[
    // sorted
    "Opaque here",
    "Unstable: provisional",
    "`doc` does not",
    "`platform`",
    "allocator",
    "brush engine's own code",
    "deserializ",
    "keep their bytes",
    "module docs",
    "semantic hash",
    "shared and immutable",
    "type docs",
];

/// The schema of this build's maps.
pub fn schema() -> Value {
    let mut schema = SchemaSettings::draft2020_12().into_generator().into_root_schema_for::<MapFile>().to_value();
    tidy(&mut schema, &limits());
    schema
}

/// The limits the texts name, by those names.
fn limits() -> BTreeMap<&'static str, String> {
    macro_rules! limits {
        ($($($path:ident)::+),* $(,)?) => { [$((stringify!($($path)::+).rsplit("::").next().unwrap_or_default().trim(), $($path)::+.to_string())),*] };
    }
    let width = doc::reference::PICTURE_WIDTH_MU;
    let mut all = BTreeMap::from(limits![
        brush::outline::MAX_OUTLINE_VERTICES,
        brush::painted::MAX_CHANNEL_SAMPLES,
        brush::ribbon::MAX_KNOTS_PER_PART,
        brush::ribbon::MAX_MOVED,
        brush::ribbon::MAX_PARTS,
        brush::ribbon::MAX_ROUGHNESS,
        brush::ribbon::TILT_QUARTER_TURN,
        doc::MapSettings::DISTANCE_PER_MU_MAX,
        doc::MapSettings::DISTANCE_PER_MU_MIN,
        doc::OwnColour::MAX,
        doc::biome::MAX_BIOME_VERTICES,
        doc::biome::MAX_SOFTNESS,
        doc::finish::MAX_CORNER_SIZE,
        doc::finish::MAX_DIVISIONS,
        doc::finish::MAX_FRAME_INSET_MU,
        doc::finish::MAX_FRAME_THICKNESS,
        doc::finish::MAX_KEY_TITLE,
        doc::finish::MAX_PLACES,
        doc::finish::MAX_SCALE_BAR_MU,
        doc::finish::MAX_TITLE_SIZE,
        doc::finish::MAX_TITLE_TEXT,
        doc::finish::MIN_CORNER_SIZE,
        doc::finish::MIN_FRAME_THICKNESS,
        doc::finish::MIN_TITLE_SIZE,
        doc::houses::MAX_ROW_LENGTH_MU,
        doc::label::MAX_CURVE_POINTS,
        doc::label::MAX_LABEL_HALO,
        doc::label::MAX_LABEL_OFFSET_MU,
        doc::label::MAX_LABEL_TEXT,
        doc::label::MAX_LETTER_SPACING,
        doc::label::MAX_LETTER_WEIGHT,
        doc::label::MAX_SIZE_SCALE,
        doc::label::MIN_LABEL_HALO,
        doc::label::MIN_LETTER_SPACING,
        doc::label::MIN_SIZE_SCALE,
        doc::layer::MAX_NAME,
        doc::layer::MAX_OBJECTS,
        doc::line::FIRST_RIVER_RECIPE,
        doc::line::MAX_AMPLITUDE_MU,
        doc::line::MAX_DASH_MU,
        doc::line::MAX_LINE_STEPS,
        doc::line::MAX_MOUTH_WIDTH_MU,
        doc::line::MAX_ROUTE_WIDTH_MU,
        doc::line::MAX_WAVELENGTH_MU,
        doc::line::MIN_DASH_MU,
        doc::line::MIN_MOUTH_WIDTH_MU,
        doc::line::MIN_ROUTE_WIDTH_MU,
        doc::line::MIN_WAVELENGTH_MU,
        doc::look::MAX_FILLED_FROM,
        doc::look::MAX_OUTLINE,
        doc::look::MAX_ROLE_COLOURS,
        doc::look::MAX_STYLE_OUTLINES,
        doc::map::MAX_CELL_AMOUNT,
        doc::map::MAX_PACKS,
        doc::map::MAX_RECORD_PARAMS,
        doc::map::MAX_TITLE,
        doc::object::MAX_AREA_VERTICES,
        doc::object::MAX_MIX,
        doc::object::MAX_SCALE,
        doc::object::MAX_SOURCES,
        doc::object::MAX_SPACING_MU,
        doc::object::MAX_WEIGHT,
        doc::object::MIN_SCALE,
        doc::object::ROTATION_STEPS,
        doc::object::SCALE_ONE,
        doc::paper::MAX_FOLDS,
        doc::quarter::MAX_QUARTER_VERTICES,
        doc::realm::MAX_REALM_VERTICES,
        doc::surface::MAX_SURFACE_VERTICES,
        doc::travel::MAX_GRID_CELL_MU,
        doc::travel::MIN_GRID_CELL_MU,
        doc::wall::MAX_TOWER_SPACING_MU,
        doc::wall::MAX_WALL_STEPS,
        doc::wall::MAX_WALL_VERTICES,
        doc::wall::MAX_WALL_WIDTH_MU,
        doc::wall_plan::MAX_CELL_LOG2,
        doc::wall_plan::MAX_PLAN_OPENINGS,
        doc::wall_plan::MAX_PLAN_ROOMS,
        doc::wall_plan::MAX_PLAN_WALLS,
        doc::wall_plan::MIN_CELL_LOG2,
    ]);
    all.insert("PICTURE_WIDTH_MU", format!("{} to {}", width.start(), width.end()));
    all
}

/// Makes what schemars gives the schema of a file: its texts for anybody to read, a field that is left out never `null`, and the
/// largest number each kind of whole number holds said, where a JSON number tells it exactly.
fn tidy(schema: &mut Value, limits: &BTreeMap<&'static str, String>) {
    match schema {
        Value::Array(all) => all.iter_mut().for_each(|s| tidy(s, limits)),
        Value::Object(o) => {
            drop_null(o);
            let text = o.get("description").and_then(Value::as_str).map(|d| plain(d, limits));
            match text {
                Some(text) if !text.is_empty() => _ = o.insert("description".into(), text.into()),
                Some(_) => _ = o.remove("description"),
                None => {}
            }
            if o.get("format").and_then(Value::as_str) == Some("uint32") {
                o.entry("maximum").or_insert(json!(u32::MAX));
            }
            for (key, s) in o.iter_mut() {
                match (key.as_str(), s) {
                    // By name: a field may be called as a keyword is.
                    ("properties" | "$defs", Value::Object(named)) => named.values_mut().for_each(|s| tidy(s, limits)),
                    ("default" | "enum" | "const" | "required", _) => {}
                    (_, s) => tidy(s, limits),
                }
            }
        }
        _ => {}
    }
}

/// Takes `null` from what a field may hold.
fn drop_null(o: &mut Map<String, Value>) {
    if o.get("default").is_some_and(Value::is_null) {
        o.remove("default");
    }
    if let Some(Value::Array(types)) = o.get_mut("type") {
        types.retain(|t| t != "null");
        if let [one] = types.as_slice() {
            let one = one.clone();
            o.insert("type".into(), one);
        }
    }
    let is_null = |s: &Value| s.get("type").is_some_and(|t| t == "null");
    if let Some(Value::Array(ways)) = o.get_mut("anyOf") {
        ways.retain(|s| !is_null(s));
        if let [Value::Object(one)] = ways.as_slice() {
            let one = one.clone();
            o.remove("anyOf");
            one.into_iter().for_each(|(k, v)| _ = o.entry(k).or_insert(v));
        }
    }
}

/// The first paragraph of `text`, a type's documentation, as a reader of the schema needs it.
fn plain(text: &str, limits: &BTreeMap<&'static str, String>) -> String {
    let first = text.split("\n\n").next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let text = without_asides(&unlinked(&first));
    let sentences: Vec<&str> = text.split_inclusive(". ").filter(|s| !OF_THE_CODE.iter().any(|code| s.contains(code))).collect();
    let text = sentences.concat();
    // Names in code: of a limit its number, of another type's field the field's.
    let mut out = String::new();
    for (n, part) in text.split('`').enumerate() {
        if n % 2 == 0 {
            out.push_str(part);
        } else if let Some(number) = limits.get(part.rsplit("::").next().unwrap_or_default()) {
            out.push_str(number);
        } else if part == "None" {
            out.push_str("left out");
        } else {
            out.push('`');
            out.push_str(part.rsplit("::").next().unwrap_or_default());
            out.push('`');
        }
    }
    out.trim_end().replace(", read against that budget", "")
}

/// `text` with each link to other documentation as its words alone.
fn unlinked(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, link)) = rest.split_once('[') {
        out.push_str(before);
        // `[x, y]` is no link: one is in code or has somewhere to go.
        match link.split_once(']') {
            Some((words, after)) if after.starts_with('(') => {
                out.push_str(words);
                rest = after.split_once(')').map_or("", |(_, after)| after);
            }
            Some((words, after)) if words.starts_with('`') && words.ends_with('`') => {
                out.push_str(words);
                rest = after;
            }
            _ => {
                out.push('[');
                rest = link;
            }
        }
    }
    out + rest
}

/// `text` without the parentheses that name a decision, a plan, an issue or a chapter of the design.
fn without_asides(text: &str) -> String {
    let tag = |word: &str| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '§' && c != '#');
        let mut letters = word.chars();
        match letters.next() {
            Some('§' | '#') => true,
            Some('A'..='Z') => word.chars().any(|c| c.is_ascii_digit()) && word.len() <= 8 && !word.contains('_') || word == "CONCEPT",
            _ => word == "module" || word == "architecture",
        }
    };
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, inside)) = rest.split_once('(') {
        let Some((aside, after)) = inside.split_once(')') else { break };
        out.push_str(before);
        if aside.split_whitespace().any(tag) {
            out.truncate(out.trim_end().len());
        } else {
            out.push('(');
            out.push_str(aside);
            out.push(')');
        }
        rest = after;
    }
    out + rest
}
