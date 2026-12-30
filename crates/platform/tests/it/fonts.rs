//! The build-script check that the faces from both manifests are the four allowlisted ones:
//! the Latin manifest must yield Source Serif 4 Regular, not just any one face, and no face
//! may appear in both manifests. Face lists only, so no font bytes are needed here; the
//! per-face SHA-256 check stays in `build.rs`.

#[path = "../../src/label_font_check.rs"]
mod label_font_check;

use label_font_check::check_label_font_faces;

const SERIF: (&str, &str) = ("Source Serif 4", "Regular");
const HEBREW: (&str, &str) = ("Noto Sans Hebrew", "Regular");
const ARABIC: (&str, &str) = ("Noto Sans Arabic", "Regular");
const DEVANAGARI: (&str, &str) = ("Noto Sans Devanagari", "Regular");

fn check(latin: &[(&str, &str)], other: &[(&str, &str)]) -> Result<(), String> {
    check_label_font_faces("fonts/latin-manifest.txt", latin, "fonts/manifest.txt", other, fantasymapcraft_platform::LABEL_FONT_HASHES)
}

#[test]
fn the_four_allowlisted_faces_split_across_the_manifests_are_accepted() {
    assert_eq!(check(&[SERIF], &[HEBREW, ARABIC, DEVANAGARI]), Ok(()), "the faces the two manifests yield together");
}

/// The Latin manifest listing Hebrew (whose bytes and hash are its own) must not be
/// accepted in Source Serif's place, even though the two manifests still yield four.
#[test]
fn a_latin_manifest_listing_hebrew_instead_of_source_serif_is_refused() {
    let e = check(&[HEBREW], &[HEBREW, ARABIC, DEVANAGARI]).unwrap_err();
    assert!(e.contains("fonts/latin-manifest.txt"), "the refusal names the Latin manifest file: {e}");
    assert!(e.contains("Source Serif 4 Regular"), "the refusal names the missing face: {e}");
}

/// One face listed in both manifests, with another thereby missing, must be refused even
/// though the two manifests still yield four entries between them.
#[test]
fn a_face_listed_in_both_manifests_is_refused() {
    let e = check(&[SERIF], &[SERIF, HEBREW, ARABIC]).unwrap_err();
    assert!(e.contains("fonts/manifest.txt") && e.contains("fonts/latin-manifest.txt"), "the refusal names both files: {e}");
    assert!(e.contains("Source Serif 4 Regular"), "the refusal names the duplicated face: {e}");
}

/// One face listed twice in one manifest, in another's place.
#[test]
fn a_face_listed_twice_in_one_manifest_is_refused() {
    let e = check(&[SERIF], &[HEBREW, ARABIC, HEBREW]).unwrap_err();
    assert!(e.contains("fonts/manifest.txt"), "the refusal names the manifest file: {e}");
    assert!(e.contains("Noto Sans Hebrew Regular"), "the refusal names the duplicated face: {e}");
}
