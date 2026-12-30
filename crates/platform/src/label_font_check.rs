//! Cross-manifest check for the optional host label faces, shared by `build.rs` and its tests.
//! `build.rs` includes this file with `#[path]`, so it must not name sibling modules: the
//! caller passes the expected faces in.

/// The one label face of the Latin manifest.
const LATIN: (&str, &str) = ("Source Serif 4", "Regular");

/// Refuse a wrong, duplicate or missing allowlisted face across the two manifests.
///
/// `latin` is what the Latin manifest yielded, `other` what the other manifest yielded, and
/// `expected` the allowlisted (family, style, SHA-256) identities. The Latin manifest must
/// yield exactly Source Serif 4 Regular, no face may appear twice across the two manifests,
/// and together they must yield exactly the expected faces. Every refusal names the manifest
/// file it came from (a missing face names both, since it is in neither).
pub fn check_label_font_faces(
    latin_manifest: &str,
    latin: &[(&str, &str)],
    manifest: &str,
    other: &[(&str, &str)],
    expected: &[(&str, &str, &str)],
) -> Result<(), String> {
    if latin != [LATIN] {
        return Err(format!("{latin_manifest}: {} {} is missing, or not its only label face", LATIN.0, LATIN.1));
    }
    if let Some((family, style)) = other.iter().find(|face| latin.contains(face)) {
        return Err(format!("{manifest}: {family} {style} is already in {latin_manifest}"));
    }
    if let Some((family, style)) = other.iter().enumerate().find_map(|(i, face)| other[..i].contains(face).then_some(face)) {
        return Err(format!("{manifest}: {family} {style} is listed twice"));
    }
    if let Some((family, style, _)) = expected.iter().find(|(f, s, _)| !latin.contains(&(*f, *s)) && !other.contains(&(*f, *s))) {
        return Err(format!("{latin_manifest} and {manifest}: {family} {style} is missing"));
    }
    if latin.len() + other.len() != expected.len() {
        return Err(format!("{latin_manifest} and {manifest}: a face that is not a label face"));
    }
    Ok(())
}
