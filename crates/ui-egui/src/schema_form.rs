//! The tool-argument sheet: a form generated from a command's parameter schema (schemars output,
//! as the registry advertises it), so every registered command can be run from the editor with
//! the same parameters the CLI and MCP take (AGENTS.md rule 14). Adapted from
//! storytold/craft-anything @ 44c89ba, `crates/ui-egui/src/schema_form.rs` (`fields`, `build`,
//! `show`), MIT OR Apache-2.0; see `third_party/vendored.toml`.
//!
//! Changed from upstream: integers are decimal only (no hex), a field that is not required and
//! left empty is left out while a required checkbox left alone is sent as false, descriptions are
//! looked up as translation keys, messages go through our i18n with the field name as a placeholder,
//! every input carries an accessible name that starts with its visible label (rule 21), the
//! widgets are plain egui ones coloured by our theme tokens, and a number's `minimum` and `maximum`
//! and exclusive bounds are shown in its hint and accessible description and refused by name before sending.

use std::collections::BTreeMap;

use egui::{RichText, Ui};
use serde_json::{Map, Value};

use crate::i18n::{tr, tr_text, trf};
use crate::theme::Tokens;

/// One field of the form.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub kind: FieldKind,
    pub required: bool,
    pub description: String,
    pub choices: Vec<String>,
    /// The schema's `minimum` and `maximum`, for numbers.
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub exclusive_min: Option<f64>,
    pub exclusive_max: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Integer,
    Number,
    Bool,
    /// Arrays and objects, edited as JSON.
    Json,
}

/// Follows a local `$ref` (`#/$defs/Name` or `#/definitions/Name`) one level.
fn resolve<'a>(schema: &'a Value, v: &'a Value) -> &'a Value {
    if let Some(r) = v.get("$ref").and_then(Value::as_str) {
        let name = r.rsplit('/').next().unwrap_or_default();
        for defs in ["$defs", "definitions"] {
            if let Some(d) = schema.get(defs).and_then(|d| d.get(name)) {
                return d;
            }
        }
    }
    v
}

fn kind_of(schema: &Value, v: &Value) -> (FieldKind, Vec<String>) {
    let v = resolve(schema, v);
    if let Some(e) = v.get("enum").and_then(Value::as_array) {
        return (FieldKind::Text, e.iter().filter_map(|x| x.as_str().map(String::from)).collect());
    }
    if let Some(any) = v.get("anyOf").or_else(|| v.get("oneOf")).and_then(Value::as_array) {
        // Option<T> is `anyOf: [T, null]`: the first branch that is not null.
        if let Some(first) = any.iter().find(|b| b.get("type").and_then(Value::as_str) != Some("null")) {
            return kind_of(schema, first);
        }
    }
    let ty = match v.get("type") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).find(|s| *s != "null").unwrap_or("string").to_string(),
        _ => "string".into(),
    };
    let kind = match ty.as_str() {
        "integer" => FieldKind::Integer,
        "number" => FieldKind::Number,
        "boolean" => FieldKind::Bool,
        "array" | "object" => FieldKind::Json,
        _ => FieldKind::Text,
    };
    (kind, Vec::new())
}

/// Inclusive and exclusive bounds of `v`, followed as [`kind_of`] follows it.
fn bounds(schema: &Value, v: &Value) -> (Option<f64>, Option<f64>, Option<f64>, Option<f64>) {
    let v = resolve(schema, v);
    if let Some(any) = v.get("anyOf").or_else(|| v.get("oneOf")).and_then(Value::as_array)
        && let Some(first) = any.iter().find(|b| b.get("type").and_then(Value::as_str) != Some("null"))
    {
        return bounds(schema, first);
    }
    (
        v.get("minimum").and_then(Value::as_f64),
        v.get("maximum").and_then(Value::as_f64),
        v.get("exclusiveMinimum").and_then(Value::as_f64),
        v.get("exclusiveMaximum").and_then(Value::as_f64),
    )
}

/// A bound as people read it: whole numbers without a decimal point.
fn shown(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { x.to_string() }
}

/// The fields a schema describes, required first.
pub fn fields(schema: &Value) -> Vec<Field> {
    let required: Vec<&str> = schema.get("required").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut out: Vec<Field> = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|props| {
            props
                .iter()
                .map(|(name, v)| {
                    let (kind, choices) = kind_of(schema, v);
                    let (min, max, exclusive_min, exclusive_max) = bounds(schema, v);
                    Field {
                        name: name.clone(),
                        kind,
                        required: required.contains(&name.as_str()),
                        description: v.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
                        choices,
                        min,
                        max,
                        exclusive_min,
                        exclusive_max,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|f| !f.required);
    out
}

/// The form's text as parameters; an error names the field in plain words.
pub fn build(fields: &[Field], values: &BTreeMap<String, String>) -> Result<Value, String> {
    let mut m = Map::new();
    for f in fields {
        let raw = values.get(&f.name).map(|s| s.trim()).unwrap_or_default();
        if raw.is_empty() {
            if f.required && f.kind == FieldKind::Bool {
                // A required checkbox left alone is off, as it shows: sent as false.
                m.insert(f.name.clone(), Value::Bool(false));
                continue;
            }
            if f.required {
                return Err(trf("{field} is required.", &[("field", &f.name)]));
            }
            continue;
        }
        let v = match f.kind {
            FieldKind::Text => Value::String(raw.to_string()),
            FieldKind::Bool => Value::Bool(raw == "true"),
            FieldKind::Integer => Value::from(raw.parse::<i64>().map_err(|_| trf("{field} must be a whole number.", &[("field", &f.name)]))?),
            FieldKind::Number => Value::from(raw.parse::<f64>().map_err(|_| trf("{field} must be a number.", &[("field", &f.name)]))?),
            FieldKind::Json => {
                serde_json::from_str(raw).map_err(|e| trf("{field} is not JSON: {detail}", &[("field", &f.name), ("detail", &e.to_string())]))?
            }
        };
        if let Some(x) = v.as_f64() {
            if let Some(lo) = f.exclusive_min
                && x <= lo
            {
                return Err(trf("{field} must be more than {min}.", &[("field", &f.name), ("min", &shown(lo))]));
            }
            if let Some(hi) = f.exclusive_max
                && x >= hi
            {
                return Err(trf("{field} must be less than {max}.", &[("field", &f.name), ("max", &shown(hi))]));
            }
            match (f.min, f.max) {
                (Some(lo), Some(hi)) if x < lo || x > hi => {
                    return Err(trf("{field} must be from {min} to {max}.", &[("field", &f.name), ("min", &shown(lo)), ("max", &shown(hi))]));
                }
                (Some(lo), None) if x < lo => return Err(trf("{field} must be at least {min}.", &[("field", &f.name), ("min", &shown(lo))])),
                (None, Some(hi)) if x > hi => return Err(trf("{field} must be at most {max}.", &[("field", &f.name), ("max", &shown(hi))])),
                _ => {}
            }
        }
        m.insert(f.name.clone(), v);
    }
    Ok(Value::Object(m))
}

/// Numeric guidance remains available while the field contains text.
fn range_text(f: &Field) -> String {
    let kind = match f.kind {
        FieldKind::Integer => tr("whole number"),
        FieldKind::Number => tr("number"),
        _ => return String::new(),
    };
    let mut text = match (f.min, f.max) {
        (Some(lo), Some(hi)) => trf("{kind} from {min} to {max}", &[("kind", kind), ("min", &shown(lo)), ("max", &shown(hi))]),
        (Some(lo), None) => trf("{kind} at least {min}", &[("kind", kind), ("min", &shown(lo))]),
        (None, Some(hi)) => trf("{kind} at most {max}", &[("kind", kind), ("max", &shown(hi))]),
        _ => kind.to_owned(),
    };
    if let Some(lo) = f.exclusive_min {
        text = trf("{range}, more than {min}", &[("range", &text), ("min", &shown(lo))]);
    }
    if let Some(hi) = f.exclusive_max {
        text = trf("{range}, less than {max}", &[("range", &text), ("max", &shown(hi))]);
    }
    text
}

/// Draws the form, and gives its first field's control; `salt` keeps two forms' ids apart.
pub fn show(ui: &mut Ui, salt: &str, fields: &[Field], values: &mut BTreeMap<String, String>) -> Option<egui::Response> {
    let t = Tokens::get(ui.ctx());
    if fields.is_empty() {
        ui.label(RichText::new(tr("This command takes no settings.")).color(t.text_dim));
        return None;
    }
    let mut first = None;
    for f in fields {
        let label = if f.required { format!("{} *", f.name) } else { f.name.clone() };
        // The field is labelled by its visible name (rule 21).
        let l = ui.label(RichText::new(&label).strong());
        let v = values.entry(f.name.clone()).or_default();
        let control = match f.kind {
            FieldKind::Bool => {
                let mut b = v == "true";
                let r = ui.checkbox(&mut b, &label);
                if r.changed() {
                    *v = b.to_string();
                }
                r
            }
            _ if !f.choices.is_empty() => {
                let text = if v.is_empty() { "—".to_string() } else { v.clone() };
                let choices = egui::ComboBox::new((salt, &f.name), &label).selected_text(text).show_ui(ui, |ui| {
                    if !f.required {
                        ui.selectable_value(v, String::new(), "—");
                    }
                    for c in &f.choices {
                        ui.selectable_value(v, c.clone(), c);
                    }
                });
                choices.response
            }
            FieldKind::Json => {
                // A code editor keeps Tab for itself, and the keyboard could not leave the field.
                let field = egui::TextEdit::multiline(v).code_editor().lock_focus(false);
                crate::theme::add_field(ui, field.desired_rows(2).desired_width(f32::INFINITY).hint_text("JSON")).labelled_by(l.id)
            }
            _ => {
                let hint = range_text(f);
                let response = crate::theme::add_field(ui, crate::theme::text_field(v).desired_width(f32::INFINITY).hint_text(&hint)).labelled_by(l.id);
                if !hint.is_empty() {
                    ui.ctx().accesskit_node_builder(response.id, |n| n.set_description(hint));
                }
                response
            }
        };
        first.get_or_insert(control);
        if !f.description.is_empty() {
            ui.add(egui::Label::new(RichText::new(tr_text(&f.description)).color(t.text_dim).small()).wrap());
        }
        ui.add_space(6.0);
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_form_follows_its_schema_and_refuses_what_it_cannot_send() {
        let schema = json!({
            "type": "object",
            "required": ["kind"],
            "properties": {
                "seed": { "type": ["integer", "null"] },
                "kind": { "$ref": "#/$defs/Kind" },
                "rings": { "type": "array" },
                "addr": { "anyOf": [{ "type": "number" }, { "type": "null" }] }
            },
            "$defs": { "Kind": { "type": "string", "enum": ["world", "city"] } }
        });
        let f = fields(&schema);
        assert!(f.first().is_some_and(|x| x.required), "required fields first");
        let by = |n: &str| f.iter().find(|x| x.name == n).cloned().unwrap();
        assert_eq!(by("kind").choices, ["world", "city"]);
        assert_eq!(by("rings").kind, FieldKind::Json);
        assert_eq!(by("addr").kind, FieldKind::Number);
        let mut v = BTreeMap::new();
        assert!(build(&f, &v).is_err(), "kind is required");
        v.insert("kind".into(), "world".into());
        v.insert("rings".into(), "[[[0,0],[1,0],[0,1]]]".into());
        assert_eq!(build(&f, &v).unwrap(), json!({ "kind": "world", "rings": [[[0, 0], [1, 0], [0, 1]]] }));
        v.insert("seed".into(), "lots".into());
        assert!(build(&f, &v).is_err());
    }

    /// A required checkbox left alone is sent as false (what it shows); an optional one is left
    /// out (the command's own default applies).
    #[test]
    fn checkboxes_left_alone_send_what_they_show_only_when_required() {
        let schema = json!({
            "type": "object",
            "required": ["on"],
            "properties": { "on": { "type": "boolean" }, "group": { "type": "boolean" } }
        });
        let f = fields(&schema);
        assert_eq!(build(&f, &BTreeMap::new()).unwrap(), json!({ "on": false }));
    }

    #[test]
    fn exclusive_bounds_are_shown_and_refused_at_the_edges() {
        for kind in ["number", "integer"] {
            let f = fields(
                &json!({"properties": {"amount": {"anyOf": [{"$ref": "#/$defs/Amount"}, {"type": "null"}]}}, "$defs": {"Amount": {"type": kind, "exclusiveMinimum": 0, "exclusiveMaximum": 2}}}),
            );
            let hint = range_text(&f[0]);
            assert!(hint.contains("more than 0") && hint.contains("less than 2"), "{hint}");
            for (raw, phrase) in [("-1", "more than"), ("0", "more than"), ("2", "less than"), ("3", "less than")] {
                let error = build(&f, &BTreeMap::from([("amount".into(), raw.into())])).unwrap_err();
                assert!(error.contains("amount") && error.contains(phrase), "{error}");
            }
            assert!(build(&f, &BTreeMap::from([("amount".into(), "1".into())])).is_ok());
        }
    }

    #[test]
    fn a_populated_number_field_keeps_its_range_in_its_accessible_description() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let f = fields(&json!({"properties": {"opacity": {"type": "integer", "minimum": 0, "maximum": 100}}}));
        let mut values = BTreeMap::from([("opacity".into(), "40".into())]);
        let h = egui_kittest::Harness::new_ui(|ui| {
            show(ui, "range", &f, &mut values);
        });
        let node = h.get_by_role(egui::accesskit::Role::TextInput);
        assert_eq!(node.accesskit_node().description(), Some(range_text(&f[0])));
        assert!(node.accesskit_node().description().unwrap().contains("0 to 100"));
    }

    /// A number's schema bounds show in its hint and are refused by name before sending.
    #[test]
    fn numbers_past_their_schema_bounds_are_refused_before_sending() {
        let schema = json!({
            "type": "object",
            "required": ["opacity"],
            "properties": { "opacity": { "type": "integer", "minimum": 0, "maximum": 100 }, "id": { "type": "integer", "minimum": 0 } }
        });
        let f = fields(&schema);
        let opacity = f.iter().find(|x| x.name == "opacity").unwrap();
        assert_eq!((opacity.min, opacity.max), (Some(0.0), Some(100.0)));
        let with = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
        assert_eq!(build(&f, &with(&[("opacity", "40")])).unwrap(), json!({ "opacity": 40 }));
        for past in ["101", "-1"] {
            let refused = build(&f, &with(&[("opacity", past)])).unwrap_err();
            assert!(refused.contains("opacity") && refused.contains("100"), "{past}: {refused}");
        }
        assert!(build(&f, &with(&[("opacity", "40"), ("id", "-3")])).is_err(), "a lower bound alone is kept too");
    }
}
