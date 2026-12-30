//! App-owned JSON to craft-i18n tables. Shared by the build script and xtask; no OS access.
use serde_json::Value;

#[path = "plural.rs"]
mod plural;

pub const LOCALES: &[(&str, &str, usize)] = &[
    ("de", "Deutsch", 2),
    ("es", "Español", 2),
    ("fi", "Suomi", 2),
    ("fr", "Français", 2),
    ("sv", "Svenska", 2),
    ("uk", "Українська", 3),
    ("zh-hans", "简体中文", 1),
];

/// A native language name is metadata, not evidence that the interface is translated.
/// The build offers a catalog only when the validated table contains a real translation row.
pub fn is_translated(table: &str) -> bool {
    table.lines().any(|line| !line.is_empty() && !line.starts_with("@id\tlanguage.name\t"))
}

/// Canonical JSON: sorted keys, two spaces, each text (including a plural array) on one line.
pub fn json(value: &Value) -> String {
    fn write(value: &Value, depth: usize) -> String {
        if let Value::Object(map) = value {
            if map.is_empty() {
                return "{}".to_owned();
            }
            let mut keys: Vec<_> = map.keys().collect();
            keys.sort();
            let rows = keys
                .into_iter()
                .map(|key| format!("{}{}: {}", "  ".repeat(depth + 1), Value::String(key.clone()), write(&map[key], depth + 1)))
                .collect::<Vec<_>>();
            format!("{{\n{}\n{}}}", rows.join(",\n"), "  ".repeat(depth))
        } else {
            value.to_string()
        }
    }
    write(value, 0) + "\n"
}

pub fn parse(file: &str, text: &str) -> Result<Value, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("{file}:{}: {e}", e.line()))?;
    let canonical = json(&value);
    if canonical != text {
        let line = canonical.lines().zip(text.lines()).position(|(a, b)| a != b).map_or(1, |i| i + 1);
        return Err(format!("{file}:{line}: use sorted JSON, two spaces and one text per line (duplicate keys are forbidden)"));
    }
    Ok(value)
}

/// `error` of [`compile`] with the file and, where it begins with a row's English, that row's line.
pub fn located(file: &str, text: &str, error: &str) -> String {
    let row = error.strip_prefix("obsolete: ").unwrap_or(error);
    let of = |line: &str| {
        let key = serde_json::Deserializer::from_str(line).into_iter::<String>().next()?.ok()?;
        Some(row.strip_prefix(key.as_str())?.starts_with(": "))
    };
    let line = text.lines().position(|line| of(line).unwrap_or(false)).map_or(1, |i| i + 1);
    format!("{file}:{line}: {error}")
}

fn object<'a>(value: &'a Value, key: &str) -> Result<&'a serde_json::Map<String, Value>, String> {
    value.get(key).and_then(Value::as_object).ok_or_else(|| format!("{key}: expected an object"))
}

/// The names of the places of `text`, sorted; an error where a brace belongs to none.
pub fn placeholders(text: &str) -> Result<Vec<&str>, String> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find(['{', '}']) {
        let from = &rest[open..];
        if !from.starts_with('{') {
            return Err("unmatched closing brace".to_owned());
        }
        let close = from.find('}').ok_or_else(|| "unclosed placeholder".to_owned())?;
        let name = &from[1..close];
        if !from.starts_with('{') || name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("malformed placeholder".to_owned());
        }
        names.push(name);
        rest = &from[close + 1..];
    }
    names.sort_unstable();
    Ok(names)
}

/// What nobody sees in the file: control characters, the byte order mark, and the marks that turn the direction of what stands after them.
fn hidden(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(c, '\u{feff}' | '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn checked(source: &str, translated: &str) -> Result<(), String> {
    if [source, translated].iter().any(|s| s.contains(hidden)) {
        return Err("unsupported invisible character".to_owned());
    }
    if source.is_empty() || placeholders(source)? != placeholders(translated)? {
        return Err("source and translation must have the same placeholders".to_owned());
    }
    if source.ends_with('…') != translated.ends_with('…') {
        return Err("keep the trailing ellipsis".to_owned());
    }
    Ok(())
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "")
}

/// Empty translations are untranslated work rows and are omitted from the built-in table.
pub fn compile(value: &Value, forms: usize) -> Result<String, String> {
    let out = active(value, forms)?;
    let obsolete = value.get("obsolete").and_then(Value::as_object).ok_or_else(|| "obsolete: expected an object".to_owned())?;
    if obsolete.keys().any(|key| !["texts", "in_context", "counted"].contains(&key.as_str())) {
        return Err("obsolete: unknown field".to_owned());
    }
    let mut old = Value::Object(obsolete.clone());
    old["language"] = Value::String("obsolete".to_owned());
    active(&old, forms).map_err(|e| format!("obsolete: {e}"))?;
    Ok(out)
}

fn active(value: &Value, forms: usize) -> Result<String, String> {
    let map = value.as_object().ok_or_else(|| "expected an object".to_owned())?;
    if map.keys().any(|k| !["language", "texts", "in_context", "counted", "obsolete"].contains(&k.as_str())) {
        return Err("unknown catalog field".to_owned());
    }
    let name = value.get("language").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or_else(|| "language: expected its own name".to_owned())?;
    if name.contains(hidden) {
        return Err("language: unsupported invisible character".to_owned());
    }
    let mut out = format!("@id\tlanguage.name\t{}\n", escape(name));
    let mut contexts = vec![("", object(value, "texts")?)];
    for (context, rows) in object(value, "in_context")? {
        if context.is_empty() {
            return Err("empty context".to_owned());
        }
        contexts.push((context, rows.as_object().ok_or_else(|| format!("{context}: expected an object"))?));
    }
    for (context, rows) in contexts {
        if context.starts_with(['@', '#']) || context.trim() != context || context.contains(['\n', '\r', '\t']) {
            return Err(format!("{context}: invalid context"));
        }
        for (source, translated) in rows {
            let translated = translated.as_str().ok_or_else(|| format!("{source}: expected text"))?;
            if !translated.is_empty() {
                checked(source, translated).map_err(|e| format!("{source}: {e}"))?;
                out += &format!("{}\t{}\t{}\n", escape(context), escape(source), escape(translated));
            }
        }
    }
    for (context, rows) in object(value, "in_context")? {
        if context.is_empty() || !rows.is_object() {
            return Err(format!("{context}: expected a named context object"));
        }
    }
    for (source, translated) in object(value, "counted")? {
        let (one, other) = source.split_once('|').filter(|(_, s)| !s.contains('|')).ok_or_else(|| format!("{source}: expected one|other"))?;
        let rows = translated.as_array().filter(|a| a.len() == forms).ok_or_else(|| format!("{source}: expected {forms} plural forms"))?;
        let rows = rows.iter().map(|v| v.as_str().ok_or_else(|| format!("{source}: plural forms must be text"))).collect::<Result<Vec<_>, _>>()?;
        if rows.iter().all(|s| s.is_empty()) {
            continue;
        }
        let (one, other) = plural::key_forms(one, other);
        checked(&one, &other).map_err(|e| format!("{source}: {e}"))?;
        for row in &rows {
            if row.is_empty() || row.contains('|') {
                return Err(format!("{source}: fill every plural form, without |"));
            }
            checked(&one, row).map_err(|e| format!("{source}: {e}"))?;
        }
        out += &format!("@plural\t{}\t{}\n", escape(&format!("{one}|{other}")), escape(&rows.join("|")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty(name: &str) -> Value {
        serde_json::json!({"language": name, "texts": {}, "in_context": {}, "counted": {}, "obsolete": {"texts": {}, "in_context": {}, "counted": {}}})
    }

    #[test]
    fn untranslated_work_rows_do_not_offer_an_untranslated_language() {
        let mut v = empty("Test");
        v["texts"]["Save"] = Value::String(String::new());
        assert!(!is_translated(&compile(&v, 2).unwrap()));
        v["texts"]["Save"] = Value::String("TEST".to_owned());
        assert!(is_translated(&compile(&v, 2).unwrap()));
        v["texts"]["Save"] = Value::String(String::new());
        v["in_context"]["tool"] = serde_json::json!({"Name":"TEST"});
        assert!(is_translated(&compile(&v, 2).unwrap()));
    }

    #[test]
    fn tables_escape_columns_and_keep_untranslated_rows_out() {
        let mut v = empty("Test");
        v["texts"]["Line\n{value}"] = Value::String("Other\t{value}\\end".to_owned());
        v["texts"]["Missing"] = Value::String(String::new());
        let table = compile(&v, 2).unwrap();
        assert!(table.contains("\tLine\\n{value}\tOther\\t{value}\\\\end\n"));
        assert!(!table.contains("Missing"));
        assert_eq!(parse("test.json", &json(&v)).unwrap(), v);
    }

    #[test]
    fn broken_placeholders_contexts_and_partial_plurals_are_refused() {
        let mut v = empty("Test");
        for bad in ["Other {lost}", "Other }", "Other {", "Other {{value}"] {
            v["texts"]["Text {value}"] = Value::String(bad.to_owned());
            assert!(compile(&v, 2).is_err(), "{bad}");
        }
        v["texts"] = serde_json::json!({});
        v["in_context"]["menu"] = Value::String("not an object".to_owned());
        assert!(compile(&v, 2).is_err());
        v["in_context"] = serde_json::json!({});
        v["counted"]["{n} item|{n} items"] = serde_json::json!(["ONE {n}", "", "MANY {n}"]);
        assert!(compile(&v, 3).is_err());
        v["counted"]["{n} item|{n} items"] = serde_json::json!(["ONE {n}", "FEW {n}", "MANY {n}"]);
        assert!(compile(&v, 3).unwrap().contains("ONE {n}|FEW {n}|MANY {n}"));
        assert!(compile(&v, 1).is_err());
    }

    #[test]
    fn a_broken_row_is_told_with_its_line() {
        let mut v = empty("Test");
        v["texts"] = serde_json::json!({"A \"quoted\": word": "TEST", "Layer: {layer}": "TEST {lost}", "Save": "TEST"});
        let text = json(&v);
        let told = located("de.json", &text, &compile(&v, 2).unwrap_err());
        let line = text.lines().position(|l| l.contains("{lost}")).unwrap() + 1;
        assert!(told.starts_with(&format!("de.json:{line}: Layer: {{layer}}: ")), "{told}");
        // The first would leave the row out in silence, the others turn round what stands after them.
        for hidden in ['\u{feff}', '\u{61c}', '\u{202e}', '\u{2067}'] {
            v["texts"] = serde_json::json!({"Save": format!("TEST{hidden}")});
            assert!(compile(&v, 2).is_err(), "{hidden:?}");
        }
    }

    #[test]
    fn spelled_out_counts_can_be_translated_without_rewriting_the_english() {
        let mut v = empty("Test");
        v["counted"]["One item|{n} items"] = serde_json::json!(["ONE {n}", "MANY {n}"]);
        let table = compile(&v, 2).unwrap();
        assert!(table.contains("One item{n}|{n} items"));
        v["counted"]["One item|{n} items"] = serde_json::json!(["ONE", "MANY {n}"]);
        assert!(compile(&v, 2).is_err());
    }

    #[test]
    fn duplicate_json_keys_cannot_silently_replace_a_translation() {
        assert!(parse("test.json", "{\n  \"texts\": {},\n  \"texts\": {}\n}\n").unwrap_err().starts_with("test.json:"));
    }
}
