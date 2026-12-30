//! Catalog maintenance; old translations are retained, never silently dropped.
use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use super::{Found, catalog};

fn empty(name: &str) -> Value {
    serde_json::json!({"language": name, "texts": {}, "in_context": {}, "counted": {}, "obsolete": {"texts": {}, "in_context": {}, "counted": {}}})
}

fn short_note(places: Option<&BTreeSet<String>>) -> String {
    let has = |part: &str| places.is_some_and(|p| p.iter().any(|place| place.contains(part)));
    if has(".desktop:") {
        return "Application menu entry or search keywords; keep keyword separators.".to_owned();
    }
    if has(".wxs:") {
        return "Installer message shown when a newer version is already installed.".to_owned();
    }
    if has("/papers/") {
        return "Paper preset name in Start and Paper; a surface the map is drawn on.".to_owned();
    }
    if has("/looks/") {
        return "Map look name in Start and Look; colours, symbols and lettering, not the application theme.".to_owned();
    }
    if has("packs/") {
        return "Display name from a map pack; its identifier and file name stay unchanged.".to_owned();
    }
    if let Some(place) = places.and_then(|p| p.iter().find(|place| place.contains("crates/ui-egui/src/panels/"))) {
        let panel = place.split("/panels/").nth(1).and_then(|s| s.split('.').next()).unwrap_or("editor");
        return format!("Window: {panel} panel, its controls or feedback.");
    }
    if has("crates/ui-egui/") || has("apps/fantasymapcraft/") {
        return "Window action, accessible description or announcement.".to_owned();
    }
    "Command sheet, map item name or feedback from the map engine; see its source locations.".to_owned()
}

pub(super) fn catalog_texts(found: &Found) -> BTreeSet<String> {
    let forms: BTreeSet<_> = found.plurals.iter().flat_map(|key| key.split('|').map(str::to_owned)).collect();
    let contextual: BTreeSet<_> = found.contexts.values().flat_map(|keys| keys.iter()).collect();
    found
        .looked_up
        .union(&found.tables)
        // "Fair {}": how the generator makes names, no text of the window.
        .filter(|s| catalog::placeholders(s).is_ok())
        .filter(|s| (!forms.contains(*s) || found.plain.contains(*s)) && (!contextual.contains(s) || found.plain.contains(*s) || found.tables.contains(*s)))
        .cloned()
        .collect()
}

/// A quoted name can be cited unchanged; a final colon introduces a literal value.
/// Possessives and unanchored predicates remain open for a human grammatical review.
fn quoted_names(text: &str) -> bool {
    let mut seen = false;
    for key in ["layer", "name", "style", "paper", "look", "place", "into", "other", "group", "title"] {
        let token = format!("{{{key}}}");
        for (at, _) in text.match_indices(&token) {
            seen = true;
            let (before, after) = (&text[..at], &text[at + token.len()..]);
            if before.trim_end().ends_with(':') && after.trim_matches(|c: char| c.is_whitespace() || ".!?…".contains(c)).is_empty() {
                continue;
            }
            let close = match before.chars().next_back() {
                Some('“') => '”',
                Some('«') => '»',
                Some('"') => '"',
                Some('\'') => '\'',
                _ => return false,
            };
            let Some(tail) = after.strip_prefix(close) else { return false };
            if ["'s", "’s"].iter().any(|ending| tail.starts_with(ending)) {
                return false;
            }
            let predicate = [" is ", " was ", " has ", " have ", " can "].iter().any(|word| tail.starts_with(word));
            let prefix = before.trim_end_matches(['“', '«', '"', '\'']).trim_end().to_ascii_lowercase();
            let anchored = ["layer", "group", "file", "package", "map", "colour", "color", "style", "look", "paper", "name", "object"]
                .iter()
                .any(|noun| prefix.split_whitespace().next_back() == Some(*noun));
            if predicate && !anchored {
                return false;
            }
        }
    }
    seen
}

/// The English texts a translator may stumble over: a list to look through, not one of faults.
pub(super) fn audit(found: &Found, reviewed: &Value) -> Result<String, String> {
    for (section, rows) in reviewed.as_object().ok_or("i18n/reviewed.json: expected an object")? {
        if !["counted", "named"].contains(&section.as_str()) {
            return Err(format!("i18n/reviewed.json: unknown section {section}"));
        }
        for (text, reason) in rows.as_object().ok_or("i18n/reviewed.json: expected review rows")? {
            if !matches!(reason.as_str(), Some("field" | "ordinal" | "version" | "subject" | "literal" | "limit")) {
                return Err(format!("i18n/reviewed.json: {text:?}: expected field, ordinal, version, subject, literal or limit"));
            }
        }
    }
    let texts: BTreeSet<_> = found.looked_up.union(&found.tables).collect();
    let forms: BTreeSet<_> = found.plurals.iter().flat_map(|key| key.split('|').map(str::to_owned)).collect();
    let counted: Vec<_> = texts
        .iter()
        .filter(|text| ["{n}", "{count}"].iter().any(|key| text.contains(key)) && (!forms.contains(**text) || found.plain.contains(**text)))
        .collect();
    let named: Vec<_> = texts
        .iter()
        .filter(|text| {
            ["layer", "name", "style", "paper", "look", "place", "into", "other", "group", "title"].iter().any(|key| text.contains(&format!("{{{key}}}")))
        })
        .collect();
    let rows = |texts: Vec<&&String>| {
        texts
            .into_iter()
            .map(|text| {
                let at = found.origins.get(*text).map(|p| p.iter().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default();
                format!("- {text:?} — {at}\n")
            })
            .collect::<String>()
    };
    let settled = |section: &str, texts: &[&&String]| texts.iter().filter(|text| reviewed[section].get(text.as_str()).is_some()).count();
    let (settled_counts, settled_names) =
        (settled("counted", &counted), named.iter().filter(|text| reviewed["named"].get(text.as_str()).is_some() || quoted_names(text)).count());
    let counted: Vec<_> = counted.into_iter().filter(|text| reviewed["counted"].get(text.as_str()).is_none()).collect();
    let named: Vec<_> = named.into_iter().filter(|text| reviewed["named"].get(text.as_str()).is_none() && !quoted_names(text)).collect();
    let gone: String = ["counted", "named"]
        .iter()
        .filter_map(|section| reviewed[section].as_object())
        .flat_map(serde_json::Map::keys)
        .filter(|key| !texts.contains(key))
        .map(|key| format!("- {key:?}\n"))
        .collect();
    Ok(format!(
        "# English texts that may be hard to translate\n\nWithout those that are right as they are: a name in quotation marks or after a last colon, and what i18n/reviewed.json names ({settled_counts} with a count, {settled_names} with a name).\n\n## With a count and no plural forms ({})\n\n{}\n## With a name that the words round it may have to agree with ({})\n\n{}\n## In i18n/reviewed.json, but no text of the program any more\n\n{gone}",
        counted.len(),
        rows(counted),
        named.len(),
        rows(named)
    ))
}

pub(super) fn run(root: &Path, update: Option<&str>, found: &Found) -> Result<(), String> {
    if let Some(code) = update
        && !catalog::LOCALES.iter().any(|(c, _, _)| *c == code)
    {
        return Err(format!("unknown catalog {code}; supported: de, es, fi, fr, sv, uk, zh-hans"));
    }
    let texts = catalog_texts(found);
    let notes_path = root.join("i18n/notes.json");
    let curated = if notes_path.exists() {
        let text = std::fs::read_to_string(&notes_path).map_err(|e| e.to_string())?;
        catalog::parse("i18n/notes.json", &text)?.as_object().cloned().ok_or("notes.json must be an object")?
    } else {
        serde_json::Map::new()
    };
    // Generated locations and broad panel hints are disposable build output. Only curated
    // semantic notes belong in the repository while English is still changing.
    let mut notes = curated.clone();
    for key in texts.iter().chain(&found.plurals) {
        let places = found.origins.get(key).or_else(|| key.split_once('|').and_then(|(one, _)| found.origins.get(one)));
        let entry = notes.entry(key.clone()).or_insert_with(|| serde_json::json!({"note": ""}));
        let entry = entry.as_object_mut().ok_or_else(|| format!("i18n/notes.json: {key:?}: expected a note object"))?;
        if entry.get("note").and_then(Value::as_str).is_none_or(str::is_empty) {
            entry.insert("note".to_owned(), Value::String(short_note(places)));
        }
        entry.insert("sources".to_owned(), serde_json::json!(places.map(|p| p.iter().cloned().collect::<Vec<_>>()).unwrap_or_default()));
    }
    for (context, keys) in &found.contexts {
        let contexts = notes
            .entry("in_context".to_owned())
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .ok_or("i18n/notes.json: in_context must be an object")?;
        let group =
            contexts.entry(context.clone()).or_insert_with(|| serde_json::json!({})).as_object_mut().ok_or("i18n/notes.json: expected a context object")?;
        for key in keys {
            let row = group
                .entry(key.clone())
                .or_insert_with(|| serde_json::json!({"note": ""}))
                .as_object_mut()
                .ok_or("i18n/notes.json: expected a contextual note object")?;
            if row.get("note").and_then(Value::as_str).is_none_or(str::is_empty) {
                row.insert(
                    "note".to_owned(),
                    Value::String(if context == "tool" && key == "Name" {
                        "Tool action: writes a name on the map.".to_owned()
                    } else if context == "date-month" {
                        "Month in a full date after a day number; use the grammatical form required here, not a standalone month label.".to_owned()
                    } else {
                        format!("Context: {context}. {}", short_note(found.origins.get(key)))
                    }),
                );
            }
            row.insert("sources".to_owned(), serde_json::json!(found.origins.get(key).map(|p| p.iter().collect::<Vec<_>>()).unwrap_or_default()));
        }
    }
    // Short captions in the menu bar and side-panel switch. Longer explanatory labels wrap.
    for key in ["File", "Edit", "View", "Help", "Properties", "Layers"] {
        if let Some(row) = notes.get_mut(key).and_then(Value::as_object_mut) {
            row.entry("max_characters".to_owned()).or_insert_with(|| Value::from(24));
        }
    }
    if let Some(row) = notes.get_mut("in_context").and_then(|n| n.get_mut("tool")).and_then(|n| n.get_mut("Name")).and_then(Value::as_object_mut) {
        row.entry("max_characters".to_owned()).or_insert_with(|| Value::from(16));
    }
    let generated = root.join("target/i18n");
    std::fs::create_dir_all(&generated).map_err(|e| e.to_string())?;
    std::fs::write(generated.join("notes.json"), catalog::json(&Value::Object(notes))).map_err(|e| e.to_string())?;
    for &(code, name, n) in catalog::LOCALES {
        let path = root.join(format!("i18n/{code}.json"));
        let file = path.display().to_string();
        let mut value = match std::fs::read_to_string(&path) {
            Ok(text) => catalog::parse(&file, &text)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && update == Some(code) => empty(name),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                println!("i18n {code}: no catalog yet; English fallback");
                continue;
            }
            Err(e) => return Err(format!("{file}:1: {e}")),
        };
        catalog::compile(&value, n).map_err(|e| catalog::located(&file, &catalog::json(&value), &e))?;
        check_limits(&value, &curated).map_err(|e| catalog::located(&file, &catalog::json(&value), &e))?;
        if update == Some(code) {
            sync(&mut value, "texts", &texts, || Value::String(String::new()))?;
            sync(&mut value, "counted", &found.plurals, || Value::Array(vec![Value::String(String::new()); n]))?;
            let mut active = value["in_context"].as_object().cloned().ok_or("in_context must be an object")?;
            let mut old = value["obsolete"]["in_context"].as_object().cloned().ok_or("obsolete.in_context must be an object")?;
            let contexts: BTreeSet<_> = active.keys().chain(found.contexts.keys()).cloned().collect();
            for context in contexts {
                let mut section = serde_json::json!({"texts": active.remove(&context).unwrap_or_else(|| serde_json::json!({})), "obsolete": {"texts": old.remove(&context).unwrap_or_else(|| serde_json::json!({}))}});
                sync(&mut section, "texts", found.contexts.get(&context).unwrap_or(&BTreeSet::new()), || Value::String(String::new()))?;
                if section["texts"].as_object().is_some_and(|m| !m.is_empty()) {
                    active.insert(context.clone(), section["texts"].take());
                }
                if section["obsolete"]["texts"].as_object().is_some_and(|m| !m.is_empty()) {
                    old.insert(context, section["obsolete"]["texts"].take());
                }
            }
            value["in_context"] = Value::Object(active);
            value["obsolete"]["in_context"] = Value::Object(old);
            std::fs::write(&path, catalog::json(&value)).map_err(|e| format!("{file}: {e}"))?;
        }
        let missing_texts = texts.iter().filter(|key| value["texts"].get(*key).and_then(Value::as_str).is_none_or(str::is_empty)).count();
        let missing_contexts = found
            .contexts
            .iter()
            .map(|(context, keys)| {
                keys.iter().filter(|key| value["in_context"].get(context).and_then(|v| v.get(*key)).and_then(Value::as_str).is_none_or(str::is_empty)).count()
            })
            .sum::<usize>();
        let missing_counts = found
            .plurals
            .iter()
            .filter(|key| value["counted"].get(*key).and_then(Value::as_array).is_none_or(|a| a.iter().all(|v| v.as_str() == Some(""))))
            .count();
        let table = catalog::compile(&value, n).map_err(|e| catalog::located(&file, &catalog::json(&value), &e))?;
        let offered = if catalog::is_translated(&table) { "offered" } else { "not offered until translated" };
        println!("i18n {code}: {missing_texts} texts, {missing_contexts} contextual rows and {missing_counts} plural rows missing; {offered}");
    }
    Ok(())
}

/// Limits are attached to a meaning, not copied into seven language files.
fn check_limits(value: &Value, notes: &serde_json::Map<String, Value>) -> Result<(), String> {
    let rows = |context: Option<&str>, source: &str, row: &Value| -> Result<(), String> {
        let note = match context {
            Some(context) => notes.get("in_context").and_then(|v| v.get(context)).and_then(|v| v.get(source)),
            None => notes.get(source),
        };
        let Some(limit) = note.and_then(|v| v.get("max_characters")).and_then(Value::as_u64) else { return Ok(()) };
        let forms: Vec<_> = row.as_array().map(|a| a.iter().collect()).unwrap_or_else(|| vec![row]);
        for form in forms {
            if form.as_str().is_some_and(|s| s.chars().count() as u64 > limit) {
                return Err(format!("{source}: longer than the {limit} characters there is room for ({})", context.unwrap_or("texts")));
            }
        }
        Ok(())
    };
    for section in ["texts", "counted"] {
        for (source, row) in value[section].as_object().ok_or("expected catalog object")? {
            rows(None, source, row)?;
        }
    }
    for (context, group) in value["in_context"].as_object().ok_or("expected contexts")? {
        for (source, row) in group.as_object().ok_or("expected context object")? {
            rows(Some(context), source, row)?;
        }
    }
    Ok(())
}

/// Human-visible metadata in our packs and packaging, without art, recipes or agent descriptions.
pub(super) fn resources(root: &Path, names: &str, found: &mut Found) -> Result<(), String> {
    fn add(found: &mut Found, file: &str, line: usize, source: &str) {
        if source.is_empty() || source == "FantasyMapCraft" {
            return;
        }
        found.tables.insert(source.to_owned());
        found.origins.entry(source.to_owned()).or_default().insert(format!("{file}:{line}"));
    }
    for name in names.split('\0').filter(|n| n.starts_with("packs/") || n.starts_with("packaging/")) {
        let path = root.join(name);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
        if name.starts_with("packs/") && name.ends_with(".toml") && !name.ends_with("ledger.toml") {
            let value: toml::Value = toml::from_str(&text).map_err(|e| format!("{name}: {e}"))?;
            if let Some(label) = value.get("name").and_then(toml::Value::as_str) {
                let line = text.lines().position(|line| line.trim_start().starts_with("name =")).map_or(1, |i| i + 1);
                add(found, name, line, label);
            }
        } else if name.ends_with(".desktop") {
            for (i, line) in text.lines().enumerate() {
                if let Some((key, value)) = line.split_once('=')
                    && ["GenericName", "Comment", "Keywords"].contains(&key)
                {
                    add(found, name, i + 1, value);
                }
            }
        } else if name.ends_with(".wxs") {
            for (i, line) in text.lines().enumerate() {
                for source in installer_words(line) {
                    add(found, name, i + 1, source);
                }
            }
        }
    }
    Ok(())
}

/// Window words in this application's installer, excluding its machine metadata.
fn installer_words(line: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for attribute in ["DowngradeErrorMessage", "Message", "Description"] {
        if let Some((_, rest)) = line.split_once(&format!("{attribute}=\""))
            && let Some((source, _)) = rest.split_once('"')
            && !source.contains("$(")
        {
            words.push(source);
        }
    }
    // The association's display name is human text; neighboring registry paths,
    // commands, ids and install-directory values are machine syntax.
    if line.contains("Key=\"Software\\Classes\\FantasyMapCraft.Map\"")
        && let Some((_, rest)) = line.split_once("Value=\"")
        && let Some((source, _)) = rest.split_once('"')
    {
        words.push(source);
    }
    words
}

/// Desktop entries use their own escaping and POSIX locale spelling, not TSV escapes.
fn desktop_entry(source: &str, catalogs: &[(&str, Value)]) -> String {
    let mut result = String::new();
    for line in source.lines() {
        result.push_str(line);
        result.push('\n');
        let Some((key, english)) = line.split_once('=') else { continue };
        if !["GenericName", "Comment", "Keywords"].contains(&key) {
            continue;
        }
        for (locale, catalog) in catalogs {
            let Some(text) = catalog["texts"].get(english).and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
            // Escape backslashes first: a translated newline cannot create another entry/key.
            let text = text.trim().replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t");
            let locale = if *locale == "zh-hans" { "zh_CN" } else { locale };
            result.push_str(&format!("{key}[{locale}]={text}\n"));
        }
    }
    result
}

/// Keep the MSI database and its summary stream in the selected language's code page.
fn installer(source: &str, locale: &str, catalog: &Value) -> Result<String, String> {
    let (language, page) = match locale {
        "en" => (1033, 1252),
        "de" => (1031, 1252),
        "es" => (3082, 1252),
        "fi" => (1035, 1252),
        "fr" => (1036, 1252),
        "sv" => (1053, 1252),
        "uk" => (1058, 1251),
        "zh-hans" => (2052, 936),
        _ => return Err(format!("unsupported installer locale {locale}")),
    };
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
            .replace('\n', "&#10;")
            .replace('\t', "&#9;")
    };
    let mut result = String::new();
    for line in source.lines() {
        let mut row = line.to_owned();
        for english in installer_words(line) {
            if let Some(text) = catalog["texts"].get(english).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                if text.contains("$(") || text.contains("!(") {
                    let key = format!("{}:", Value::String(english.to_owned()));
                    let line = catalog::json(catalog).lines().position(|row| row.trim_start().starts_with(&key)).map_or(1, |i| i + 1);
                    return Err(format!("i18n/{locale}.json:{line}: installer translation contains a preprocessor expression: {english:?}"));
                }
                row = row.replace(&format!("=\"{english}\""), &format!("=\"{}\"", escape(text)));
            }
        }
        if locale != "en" {
            if row.contains("<Product ") {
                row = row.replace("Language=\"1033\"", &format!("Language=\"{language}\" Codepage=\"{page}\""));
            }
            if row.contains("<Package ") {
                row = row.replacen("<Package ", &format!("<Package SummaryCodepage=\"{page}\" "), 1);
            }
        }
        result.push_str(&row);
        result.push('\n');
    }
    Ok(result)
}

/// Produce package inputs from the same validated, optional catalogs as the window.
pub(super) fn packaging(root: &Path, names: &str) -> Result<(), String> {
    let mut catalogs = Vec::new();
    for &(code, _, forms) in catalog::LOCALES {
        let file = format!("i18n/{code}.json");
        let text = match std::fs::read_to_string(root.join(&file)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{file}: {e}")),
        };
        let value = catalog::parse(&file, &text)?;
        catalog::compile(&value, forms).map_err(|e| catalog::located(&file, &text, &e))?;
        catalogs.push((code, value));
    }
    let out = root.join("target/i18n/packaging");
    // Nothing stays of a language whose translations are gone: package.sh takes what it finds here. Only what is made here goes.
    let made = |dir: &Path, kind: &str| -> Result<(), String> {
        let Ok(files) = std::fs::read_dir(dir) else { return Ok(()) };
        for file in files.flatten().map(|f| f.path()).filter(|f| f.is_file() && f.extension().is_some_and(|e| e == kind)) {
            std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        Ok(())
    };
    made(&out, "desktop")?;
    for language in std::fs::read_dir(out.join("windows")).into_iter().flatten().flatten() {
        made(&language.path(), "wxs")?;
    }
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    for name in names.split('\0').filter(|name| name.starts_with("packaging/") && (name.ends_with(".desktop") || name.ends_with(".wxs"))) {
        let source = std::fs::read_to_string(root.join(name)).map_err(|e| format!("{name}: {e}"))?;
        let basename = Path::new(name).file_name().ok_or("package input has no file name")?;
        if name.ends_with(".desktop") {
            std::fs::write(out.join(basename), desktop_entry(&source, &catalogs)).map_err(|e| e.to_string())?;
        } else {
            let windows = out.join("windows");
            for (code, value) in std::iter::once(("en", serde_json::json!({"texts":{}}))).chain(catalogs.iter().map(|(code, value)| (*code, value.clone()))) {
                if code != "en"
                    && !catalog::is_translated(&catalog::compile(&value, catalog::LOCALES.iter().find(|(c, _, _)| *c == code).map_or(2, |(_, _, n)| *n))?)
                {
                    continue;
                }
                let dir = windows.join(code);
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                std::fs::write(dir.join(basename), installer(&source, code, &value)?).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

fn sync(value: &mut Value, section: &str, wanted: &BTreeSet<String>, empty: impl Fn() -> Value) -> Result<(), String> {
    let mut active = value[section].as_object().cloned().ok_or_else(|| format!("{section}: expected object"))?;
    let mut old = value["obsolete"][section].as_object().cloned().ok_or_else(|| format!("obsolete.{section}: expected object"))?;
    let removed: Vec<_> = active.keys().filter(|k| !wanted.contains(*k)).cloned().collect();
    for key in removed {
        if let Some(v) = active.remove(&key) {
            old.insert(key, v);
        }
    }
    for key in wanted {
        if !active.contains_key(key) {
            active.insert(key.clone(), old.remove(key).unwrap_or_else(&empty));
        }
    }
    value[section] = Value::Object(active);
    value["obsolete"][section] = Value::Object(old);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installer_of_translations_that_are_gone_goes_and_nothing_else() {
        let root = std::env::temp_dir().join(format!("fmc-installers-{}", std::process::id()));
        let at = |name: &str| root.join("target/i18n/packaging").join(name);
        for name in ["old.desktop", "windows/de/setup.wxs"] {
            std::fs::create_dir_all(at(name).parent().unwrap()).unwrap();
            std::fs::write(at(name), "made earlier").unwrap();
        }
        std::fs::write(at("finished-portable.zip"), "a package put here").unwrap();
        packaging(&root, "").unwrap();
        let left = ["old.desktop", "windows/de/setup.wxs", "finished-portable.zip"].map(|name| at(name).exists());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(left, [false, false, true]);
    }

    #[test]
    fn quoted_names_and_final_colons_settle_but_name_dependent_grammar_stays_open() {
        assert!(quoted_names("Selected objects in “{layer}”."));
        assert!(quoted_names("Not shown here: {name}."));
        assert!(quoted_names("The colour “{name}” is now red."));
        for text in ["Selected in {layer}.", "“{name}”'s outline", "“{name}” is red.", "From {name}: choose {other}"] {
            assert!(!quoted_names(text), "{text}");
        }
    }

    #[test]
    fn review_decisions_exclude_only_exact_keys_and_reject_unknown_reasons() {
        let mut found = Found::default();
        found.looked_up.extend(["Point {n}".into(), "{n} objects".into(), "Layer: {layer}".into(), "In {layer}".into()]);
        let reviewed = serde_json::json!({"counted":{"Point {n}":"ordinal"}, "named":{"Layer: {layer}":"field"}});
        let shown = audit(&found, &reviewed).unwrap();
        assert!(!shown.contains("- \"Point {n}\"") && !shown.contains("- \"Layer: {layer}\""));
        assert!(shown.contains("{n} objects") && shown.contains("In {layer}"));
        found.looked_up.insert("Points {n}".into());
        assert!(audit(&found, &reviewed).unwrap().contains("Points {n}"), "changed English is open again");
        assert!(audit(&found, &serde_json::json!({"named":{"In {layer}":"ignore"}})).is_err());
    }

    #[test]
    fn narrow_place_limits_apply_to_contexts_and_every_plural_form() {
        let notes = serde_json::json!({"in_context": {"tool": {"Name": {"max_characters": 8}}}, "{n} item|{n} items": {"max_characters": 12}});
        let mut v = empty("Test");
        v["in_context"]["tool"] = serde_json::json!({"Name":"Write"});
        v["counted"]["{n} item|{n} items"] = serde_json::json!(["ONE {n}", "MANY {n}"]);
        assert!(check_limits(&v, notes.as_object().unwrap()).is_ok());
        v["in_context"]["tool"]["Name"] = Value::String("A name that is too long".to_owned());
        assert!(check_limits(&v, notes.as_object().unwrap()).unwrap_err().contains("tool"));
        v["in_context"]["tool"]["Name"] = Value::String(String::new());
        v["counted"]["{n} item|{n} items"][1] = Value::String("Far too many items {n}".to_owned());
        assert!(check_limits(&v, notes.as_object().unwrap()).is_err());
    }

    #[test]
    fn installer_translations_escape_attributes_keep_machine_keys_and_reject_macros() {
        let source = "<Product Id=\"fixed\" Language=\"1033\">\n<Package Description=\"FantasyMapCraft $(var.Shown)\" />\n<Condition Message=\"Needs Windows.\">CHECK</Condition>\n";
        let mut value = serde_json::json!({"texts":{"Needs Windows.":"TEST \"<&>\""}});
        assert_eq!(installer(source, "en", &serde_json::json!({})).unwrap(), source);
        let shown = installer(source, "uk", &value).unwrap();
        assert!(shown.contains("Message=\"TEST &quot;&lt;&amp;&gt;&quot;\""));
        assert!(shown.contains("Id=\"fixed\"") && shown.contains(">CHECK</Condition>"));
        assert!(shown.contains("$(var.Shown)"), "existing build macros stay");
        assert!(shown.contains("Codepage=\"1251\"") && !shown.contains("Language=\"1033\""));
        value["texts"]["Needs Windows."] = Value::String("$(env.TEST)".into());
        let error = installer(source, "uk", &value).unwrap_err();
        assert!(error.split(':').nth(1).and_then(|line| line.parse::<usize>().ok()).is_some(), "{error}");
    }

    #[test]
    fn installer_conditions_and_menu_words_are_cataloged_but_machine_values_are_not() {
        let source = r#"<Condition Message="Needs Windows.">CHECK</Condition>
<MajorUpgrade DowngradeErrorMessage="A version is installed." />
<Shortcut Description="Make maps" />
<Package Description="FantasyMapCraft $(var.Shown)" />
<RegistryValue Key="Software\Classes\FantasyMapCraft.Map" Value="FantasyMapCraft map" />
<RegistryValue Key="Software\FantasyMapCraft" Name="InstallDir" Value="[INSTALLFOLDER]" />"#;
        let words: Vec<_> = source.lines().flat_map(installer_words).collect();
        assert!(words.contains(&"Needs Windows.") && words.contains(&"A version is installed."));
        assert!(words.contains(&"Make maps") && words.contains(&"FantasyMapCraft map"));
        assert!(!words.iter().any(|text| text.contains("$(") || text.contains("INSTALLFOLDER")));
    }

    #[test]
    fn desktop_translations_preserve_identity_fallback_and_cannot_inject_keys() {
        let source = "[Desktop Entry]\nName=FantasyMapCraft\nComment=Make maps\nGenericName=Map Maker\nExec=fantasymapcraft %f\n";
        assert_eq!(desktop_entry(source, &[]), source);
        let catalogs = [("zh-hans", serde_json::json!({"texts":{"Make maps":"TEST\nExec=other\\path", "Map Maker":""}}))];
        let result = desktop_entry(source, &catalogs);
        assert!(result.contains("Comment[zh_CN]=TEST\\nExec=other\\\\path\n"));
        assert!(!result.lines().any(|line| line == "Exec=other"));
        assert!(result.contains("Name=FantasyMapCraft\n") && result.contains("Exec=fantasymapcraft %f\n"));
        assert!(!result.contains("GenericName["), "an empty translation keeps English");
    }

    #[test]
    fn removed_words_keep_their_translation_and_return_with_it() {
        let mut v = empty("Test");
        v["texts"]["Save"] = Value::String("existing translation".to_owned());
        sync(&mut v, "texts", &BTreeSet::new(), || Value::String(String::new())).unwrap();
        assert!(v["texts"].get("Save").is_none());
        assert_eq!(v["obsolete"]["texts"]["Save"], "existing translation");
        sync(&mut v, "texts", &BTreeSet::from(["Save".to_owned()]), || Value::String(String::new())).unwrap();
        assert_eq!(v["texts"]["Save"], "existing translation");
        assert!(v["obsolete"]["texts"].get("Save").is_none());
    }
}
