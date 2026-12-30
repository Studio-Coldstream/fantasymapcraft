//! Command reference and E6.4 coverage, from the CLI's assembled registry.
use std::collections::BTreeSet;
use std::path::Path;

use craft_xtask::runner;
use serde_json::Value;

const UNTESTED: &[(&str, &str)] = &[
    // sorted
];

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key].as_str().ok_or_else(|| format!("descriptor lacks string {key}: {v}"))
}

fn eligible(path: &str) -> bool {
    (path.starts_with("crates/") || path.starts_with("apps/"))
        && path.contains("/tests/")
        && path.ends_with(".rs")
        && !matches!(path, "crates/tools/tests/it/hunt.rs" | "crates/engine/tests/it/panic_hunt.rs")
}

/// Read string tokens, skipping comments, including raw strings. Command names are ASCII;
/// JSON-compatible escapes in ordinary strings are decoded as well.
fn literals(text: &str) -> BTreeSet<String> {
    let b = text.as_bytes();
    let mut i = 0;
    let mut found = BTreeSet::new();
    while i < b.len() {
        if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if b[i..].starts_with(b"/*") {
            i += 2;
            let mut depth = 1;
            while i < b.len() && depth > 0 {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else if b[i] == b'r' {
            let start = i;
            i += 1;
            while b.get(i) == Some(&b'#') {
                i += 1;
            }
            let hashes = i - start - 1;
            if b.get(i) != Some(&b'"') {
                continue;
            }
            i += 1;
            let content = i;
            while i < b.len() {
                if b[i] == b'"' && b.get(i + 1..i + 1 + hashes).is_some_and(|s| s.iter().all(|c| *c == b'#')) {
                    found.insert(text[content..i].to_owned());
                    i += 1 + hashes;
                    break;
                }
                i += 1;
            }
        } else if b[i] == b'"' {
            let start = i;
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i = (i + 2).min(b.len());
                } else if b[i] == b'"' {
                    i += 1;
                    if let Ok(s) = serde_json::from_str::<String>(&text[start..i]) {
                        found.insert(s);
                    }
                    break;
                } else {
                    i += 1;
                }
            }
        } else if b[i] == b'\'' && b.get(i + 2) == Some(&b'\'') {
            i += 3;
        } else {
            i += 1;
        }
    }
    found
}

fn evidence(root: &Path) -> Result<BTreeSet<String>, String> {
    fn walk(root: &Path, rel: &str, found: &mut BTreeSet<String>) -> Result<(), String> {
        for entry in std::fs::read_dir(root.join(rel)).map_err(|e| format!("{rel}: {e}"))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = format!("{rel}/{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                walk(root, &path, found)?;
            } else if kind.is_file() && eligible(&path) {
                found.extend(literals(&std::fs::read_to_string(entry.path()).map_err(|e| format!("{path}: {e}"))?));
            }
        }
        Ok(())
    }
    let mut found = BTreeSet::new();
    for dir in ["crates", "apps"] {
        walk(root, dir, &mut found)?;
    }
    Ok(found)
}

fn validate(list: &[Value], tests: &BTreeSet<String>, untested: &[(&str, &str)]) -> Result<(), String> {
    if list.is_empty() {
        return Err("empty command registry".into());
    }
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for v in list {
        let id = field(v, "id")?;
        let name = field(v, "cli_name")?;
        if !ids.insert(id) {
            return Err(format!("duplicate id: {id}"));
        }
        if !names.insert(name) {
            return Err(format!("duplicate CLI name: {name}"));
        }
        if v["inputSchema"]["type"] != "object" {
            return Err(format!("{id}: non-object schema"));
        }
        let tested = tests.contains(id) || tests.contains(name);
        let ready = v["status"]["ready"].as_bool().ok_or_else(|| format!("{id}: missing ready status"))?;
        if !ready && v["status"]["partial"].as_str().is_none_or(str::is_empty) {
            return Err(format!("{id}: missing partial note"));
        }
        if ready && !tested && !untested.iter().any(|(u, _)| *u == id) {
            return Err(format!("{id}: ready command has no test"));
        }
    }
    for (id, reason) in untested {
        let v = list.iter().find(|v| v["id"] == *id).ok_or_else(|| format!("stale UNTESTED: {id} is not a command"))?;
        if tests.contains(*id) || tests.contains(field(v, "cli_name")?) {
            return Err(format!("stale UNTESTED: {id} now has a test"));
        }
        if reason.trim().is_empty() {
            return Err(format!("UNTESTED: {id} needs a reason"));
        }
    }
    Ok(())
}

fn inline(s: &str) -> String {
    s.replace('\\', "\\\\").replace('`', "\\`").replace('*', "\\*").replace('_', "\\_").replace(['\r', '\n'], " ")
}

fn schema_type(schema: &Value, root: &Value, depth: usize) -> String {
    if depth > 32 {
        return "unspecified".into();
    }
    // A value of a choice is named, not only its type (#872): `"a4" | "letter"`, not `string | string`.
    if let Some(value) = schema.get("const") {
        return value.to_string();
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        return values.iter().map(Value::to_string).collect::<Vec<_>>().join(" | ");
    }
    if let Some(t) = schema.get("type") {
        if let Some(parts) = t.as_array() {
            return parts.iter().map(|p| p.as_str().unwrap_or("unspecified")).collect::<Vec<_>>().join(" | ");
        }
        return t.as_str().unwrap_or("unspecified").to_owned();
    }
    if let Some(reference) = schema["$ref"].as_str().and_then(|r| r.strip_prefix('#'))
        && let Some(target) = root.pointer(reference)
    {
        return schema_type(target, root, depth + 1);
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(parts) = schema[key].as_array() {
            return parts.iter().map(|p| schema_type(p, root, depth + 1)).collect::<Vec<_>>().join(" | ");
        }
    }
    "unspecified".into()
}

fn markdown(list: &[Value]) -> Result<String, String> {
    let mut out = "<!-- Generated by `cargo xtask tools --write`; do not edit by hand. -->\n\n# Command reference\n".to_owned();
    let mut areas = BTreeSet::new();
    for command in list {
        let area = field(command, "area")?;
        if !areas.insert(area) {
            continue;
        }
        out.push_str(&format!("\n## {}\n", inline(area)));
        for v in list.iter().filter(|v| v["area"] == area) {
            out.push_str(&format!("\n### {}\n\n", inline(field(v, "id")?)));
            for (label, key) in [("CLI name", "cli_name"), ("Title", "title"), ("Summary", "summary")] {
                out.push_str(&format!("- {label}: {}\n", inline(field(v, key)?)));
            }
            for (label, key) in [("Modes", "modes"), ("Effects", "effects")] {
                let values = v[key].as_array().ok_or_else(|| format!("missing {key}"))?;
                let values: Vec<_> = values.iter().map(|x| inline(x.as_str().unwrap_or(""))).collect();
                let values = if values.is_empty() { "none".to_owned() } else { values.join(", ") };
                out.push_str(&format!("- {label}: {values}\n"));
            }
            let status = if v["status"]["ready"] == true { "ready".to_owned() } else { format!("partial: {}", inline(field(&v["status"], "partial")?)) };
            out.push_str(&format!("- Status: {status}\n"));
            match v["inputSchema"]["properties"].as_object() {
                Some(properties) if !properties.is_empty() => out.push_str("\nParameters:\n\n"),
                _ => out.push_str("\nParameters: none\n"),
            }
            if let Some(properties) = v["inputSchema"]["properties"].as_object() {
                let mut properties: Vec<_> = properties.iter().collect();
                properties.sort_by_key(|(name, _)| *name);
                for (name, schema) in properties {
                    let required = v["inputSchema"]["required"].as_array().is_some_and(|r| r.iter().any(|r| r == name));
                    let ty = schema_type(schema, &v["inputSchema"], 0);
                    let description = schema["description"].as_str().map(|s| format!(": {}", inline(s))).unwrap_or_default();
                    out.push_str(&format!("- {} — {}; {}{description}\n", inline(name), inline(&ty), if required { "required" } else { "optional" }));
                }
            }
        }
    }
    Ok(out)
}

pub fn run(root: &Path, write: bool) -> Result<(), String> {
    let mut cmd = runner::cargo(root);
    cmd.args(["run", "--locked", "-q", "-p", "fantasymapcraft-cli", "--", "tools", "--json"]);
    let output = cmd.output().map_err(|e| format!("can't run CLI tools: {e}"))?;
    if !output.status.success() {
        return Err(format!("CLI tools failed: {}", String::from_utf8_lossy(&output.stderr)));
    }
    let json: Value = serde_json::from_slice(&output.stdout).map_err(|e| format!("CLI tools JSON: {e}"))?;
    let list = json["tools"].as_array().ok_or("CLI tools JSON lacks tools list")?;
    let tests = evidence(root)?;
    validate(list, &tests, UNTESTED)?;
    let expected = markdown(list)?;
    let path = root.join("docs/tools.md");
    if write {
        std::fs::write(&path, &expected).map_err(|e| e.to_string())?;
    } else {
        let actual = std::fs::read_to_string(&path).map_err(|e| format!("docs/tools.md: {e}; run `cargo xtask tools --write`"))?;
        if actual != expected {
            let line =
                actual.lines().zip(expected.lines()).position(|(a, b)| a != b).unwrap_or_else(|| actual.lines().count().min(expected.lines().count())) + 1;
            return Err(format!("docs/tools.md differs at line {line}; run `cargo xtask tools --write`"));
        }
    }
    let mut partial = 0;
    for v in list.iter().filter(|v| v["status"]["ready"] != true) {
        partial += 1;
        println!("tools: {} partial: {}", field(v, "id")?, field(&v["status"], "partial")?);
    }
    println!("tools: {} commands ({} ready, {partial} partial); {} UNTESTED backlog entries", list.len(), list.len() - partial, UNTESTED.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn command() -> Value {
        json!({"id":"map.test", "cli_name":"map-test", "title":"Test", "summary":"Test map", "area":"map", "modes":["world"], "effects":[], "status":{"ready":true}, "inputSchema":{"type":"object", "properties":{"seed":{"type":"integer", "description":"Seed"}}, "required":["seed"]}})
    }
    #[test]
    fn parameters_say_whether_they_are_required_and_name_every_type() {
        let mut c = command();
        c["inputSchema"]["properties"]["scale"] = json!({"type":["number","null"]});
        let text = markdown(&[c]).unwrap();
        let line = |name: &str| text.lines().find(|l| l.starts_with(&format!("- {name} "))).unwrap().to_owned();
        assert!(line("seed").contains("required") && line("scale").contains("optional"));
        assert!(line("scale").contains("number") && line("scale").contains("null") && !line("scale").contains('['));
        assert!(!text.lines().any(|l| l.trim_end().ends_with(':') && l.starts_with("- ")), "an empty field");
    }
    #[test]
    fn a_choice_is_named_by_its_values_even_when_it_may_be_left_out() {
        let mut c = command();
        c["inputSchema"]["$defs"] = json!({"Shape":{"oneOf":[{"type":"string","const":"a4","description":"A4"},{"type":"string","enum":["letter","square"]}]}});
        c["inputSchema"]["properties"]["shape"] = json!({"anyOf":[{"$ref":"#/$defs/Shape"},{"type":"null"}]});
        let text = markdown(&[c]).unwrap();
        let line = text.lines().find(|l| l.starts_with("- shape ")).unwrap();
        assert!(["\"a4\"", "\"letter\"", "\"square\"", "null"].iter().all(|v| line.contains(v)) && !line.contains("string"), "{line}");
    }
    #[test]
    fn ready_requires_evidence_partial_is_reported() {
        let mut c = command();
        assert!(validate(std::slice::from_ref(&c), &BTreeSet::new(), &[]).unwrap_err().contains("ready command has no test"));
        c["status"] = json!({"ready":false,"partial":"Pending"});
        assert!(validate(std::slice::from_ref(&c), &BTreeSet::new(), &[]).is_ok());
        assert!(markdown(&[c]).unwrap().contains("partial: Pending"));
    }
    #[test]
    fn stale_backlog_fails() {
        let c = command();
        assert!(validate(std::slice::from_ref(&c), &BTreeSet::new(), &[("gone", "no test yet")]).unwrap_err().contains("ready command"));
        let tests = BTreeSet::from(["map-test".into()]);
        assert!(validate(std::slice::from_ref(&c), &tests, &[("gone", "no test yet")]).unwrap_err().contains("not a command"));
        assert!(validate(&[c], &tests, &[("map.test", "no test yet")]).unwrap_err().contains("now has a test"));
    }
    #[test]
    fn duplicate_ids_and_cli_names_fail() {
        let a = command();
        let tests = BTreeSet::from(["map-test".into()]);
        assert!(validate(&[a.clone(), a.clone()], &tests, &[]).unwrap_err().contains("duplicate id"));
        let mut b = a.clone();
        b["id"] = json!("other");
        assert!(validate(&[a, b], &tests, &[]).unwrap_err().contains("duplicate CLI name"));
    }
    #[test]
    fn non_object_schema_fails() {
        let mut c = command();
        c["inputSchema"]["type"] = json!("array");
        assert!(validate(&[c], &BTreeSet::new(), &[]).unwrap_err().contains("non-object schema"));
    }
    #[test]
    fn hunts_and_comments_are_not_evidence() {
        for path in ["crates/tools/tests/it/hunt.rs", "crates/engine/tests/it/panic_hunt.rs", "crates/tools/src/lib.rs"] {
            assert!(!eligible(path));
        }
        assert!(eligible("apps/example/tests/it/main.rs"));
        let found = literals("// \"comment\"\n/* \"nested\" /* \"also\" */ */ let a = \"map.test\"; let b = r#\"map-test\"#;");
        assert!(found.contains("map.test") && found.contains("map-test"));
        assert!(!found.contains("comment") && !found.contains("nested") && !found.contains("also"));
    }
}
