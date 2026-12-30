//! A map file as a later version of the program might write it, for the tests of what this version does with one
//! (`docs/map-format.md` §5): it is not opened, and never changed.

use fantasymapcraft_format::zip::{self, Entry};
use fantasymapcraft_format::{BundleLimits, FormatError, bundle};
use serde_json::{Value, json};

/// What is said of [`file()`], in every program.
pub const SAYS: &str =
    "This map was made with a newer FantasyMapCraft (1.3 or later; it uses upright maps). Update the program to open it. The file has not been changed.";

/// The same of the file called `name`, by its name.
pub fn says_of(name: &str) -> String {
    SAYS.replacen("This map", &format!("“{name}”"), 1)
}

/// `map`, a map file of this version, as a later program's whose map uses a made-up feature of its: the file lists it, and has a
/// field and an entry this version does not know.
pub fn file(map: &[u8]) -> Result<Vec<u8>, FormatError> {
    rewrite(map, &|m| m["uses"] = json!([{ "id": "upright-maps", "name": "Upright maps", "since": "1.3" }]))
}

/// `map` as a file of the next version of the format, which says no more than that.
pub fn next_version(map: &[u8]) -> Result<Vec<u8>, FormatError> {
    rewrite(map, &|m| m["version"] = json!(bundle::VERSION + 1))
}

fn rewrite(map: &[u8], how: &dyn Fn(&mut Value)) -> Result<Vec<u8>, FormatError> {
    let document = |d: &mut Value| d["settings"]["weather"] = json!({ "rain": true });
    changed(map, how, &document, &[Entry::stored("preview.png", b"a picture")])
}

/// `map` as the earlier drafts of this version had it, with a second number in it.
pub fn draft(map: &[u8]) -> Result<Vec<u8>, FormatError> {
    changed(map, &|m| (m["min_reader"], m["unstable"]) = (json!(bundle::VERSION), json!(true)), &|_| {}, &[])
}

/// `map` as the program `app_version` (`fantasymapcraft/0.1.1`) saved it.
pub fn saved_by(map: &[u8], app_version: &str) -> Result<Vec<u8>, FormatError> {
    changed(map, &|m| m["app_version"] = json!(app_version), &|_| {}, &[])
}

/// `map` as a draft of this version could have it, with the layers and groups of its core layer `core` (`world.land`) in another order:
/// those at the places `order`, from the bottom.
pub fn with_order(map: &[u8], core: &str, order: &[usize]) -> Result<Vec<u8>, FormatError> {
    let document = |d: &mut Value| {
        for layer in d["layers"].as_array_mut().into_iter().flatten().filter(|c| c["kind"] == core) {
            let nodes = layer["nodes"].take();
            layer["nodes"] = order.iter().map(|&i| nodes[i].clone()).collect();
        }
    };
    changed(map, &|m| m["unstable"] = json!(true), &document, &[])
}

/// `map` with `extras` after its three entries, by their whole names.
pub fn with_extras(map: &[u8], extras: &[(&str, &[u8])]) -> Result<Vec<u8>, FormatError> {
    let more: Vec<Entry<'_>> = extras.iter().map(|(name, data)| Entry::deflated(name, data)).collect();
    changed(map, &|_| {}, &|_| {}, &more)
}

/// `map` as an older program of development wrote it, in version 0.
pub fn older(map: &[u8]) -> Result<Vec<u8>, FormatError> {
    changed(map, &|m| (m["version"], m["min_reader"], m["unstable"]) = (json!(0), json!(0), json!(true)), &|_| {}, &[])
}

/// `map` as a program of development wrote it before the map's type was chosen: with the former type, and marked `unstable`.
pub fn former_type(map: &[u8]) -> Result<Vec<u8>, FormatError> {
    let limits = BundleLimits::default();
    let mut entries = zip::read(map, &limits)?;
    let [mimetype, meta, ..] = entries.as_mut_slice() else { return Err(FormatError::MissingEntry { entry: "meta.json" }) };
    mimetype.data = bundle::FORMER_MIMETYPE.as_bytes().into();
    let mut said: Value = serde_json::from_slice(&meta.data).map_err(|_| FormatError::MissingEntry { entry: "meta.json" })?;
    said["unstable"] = json!(true);
    meta.data = said.to_string().into_bytes().into();
    zip::write(&entries, &limits)
}

/// `map` with its `meta.json` and its document changed, and `more` entries after them. Its document is stored, as version 0's is.
fn changed(map: &[u8], meta: &dyn Fn(&mut Value), document: &dyn Fn(&mut Value), more: &[Entry<'_>]) -> Result<Vec<u8>, FormatError> {
    let limits = BundleLimits::default();
    let entries = zip::read(map, &limits)?;
    let [mimetype, first, second] = entries.as_slice() else { return Err(FormatError::MissingEntry { entry: "document.json" }) };
    let change = |entry: &Entry<'_>, name: &'static str, how: &dyn Fn(&mut Value)| {
        let mut value: Value = serde_json::from_slice(&entry.data).map_err(|_| FormatError::MissingEntry { entry: name })?;
        how(&mut value);
        Ok::<_, FormatError>(value.to_string())
    };
    let (meta, document) = (change(first, "meta.json", meta)?, change(second, "document.json", document)?);
    let mut entries = vec![mimetype.clone(), Entry::stored("meta.json", meta.as_bytes()), Entry::stored("document.json", document.as_bytes())];
    entries.extend_from_slice(more);
    zip::write(&entries, &limits)
}
