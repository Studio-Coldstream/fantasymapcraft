//! Writes `docs/map-format.schema.json`, the schema of a map file as this version of the code reads one
//! (`format::schema`): run it after a change to the format, and look at what changed.
//!
//! `cargo run -p fantasymapcraft-testkit --example schema`

fn main() -> Result<(), String> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/map-format.schema.json");
    let text = serde_json::to_string_pretty(&fantasymapcraft_format::schema::schema()).map_err(|e| e.to_string())?;
    std::fs::write(&file, text + "\n").map_err(|e| format!("{}: {e}", file.display()))
}
