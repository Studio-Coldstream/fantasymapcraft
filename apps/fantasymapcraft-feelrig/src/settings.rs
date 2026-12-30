//! The saved knobs, `settings.toml` in the rig's output folder: read at start, written by the
//! panel's Save.

use std::io::Read as _;
use std::path::Path;

use fantasymapcraft_brush_model::Recipe;

use crate::knobs::Knobs;

/// The largest settings file read, in bytes.
pub const MAX_SETTINGS_BYTES: u64 = 1 << 20;

/// The knobs saved at `path`, or the defaults; with a message for the status line when the file
/// was there but not used. Only a missing file gives the defaults without a word: a file that
/// cannot be read (permissions, a folder in its place, an error while reading), is larger than
/// [`MAX_SETTINGS_BYTES`], is not UTF-8, TOML or valid knobs, is reported.
pub fn load(path: &Path, recipes: &[Recipe]) -> (Knobs, Option<String>) {
    let defaults = Knobs::defaults(recipes);
    let not_used = |why: String| (Knobs::defaults(recipes), Some(format!("{} was not used: {why}", path.display())));
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (defaults, None),
        Err(e) => return not_used(e.to_string()),
    };
    let mut bytes = Vec::new();
    if let Err(e) = file.take(MAX_SETTINGS_BYTES + 1).read_to_end(&mut bytes) {
        return not_used(e.to_string());
    }
    if bytes.len() as u64 > MAX_SETTINGS_BYTES {
        return not_used(format!("it is larger than {MAX_SETTINGS_BYTES} bytes"));
    }
    let knobs = String::from_utf8(bytes)
        .map_err(|_| "it is not UTF-8 text".to_owned())
        .and_then(|t| toml::from_str::<Knobs>(&t).map_err(|e| e.to_string()))
        .and_then(|k| k.validate(recipes).map(|()| k));
    match knobs {
        Ok(k) => (k, Some(format!("Knobs loaded from {}.", path.display()))),
        Err(e) => not_used(e),
    }
}
