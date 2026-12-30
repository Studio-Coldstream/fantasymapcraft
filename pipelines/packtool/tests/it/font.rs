//! The faces kept here (D257, D264): Lex Gwyndor, the Pencil looks' lettering face cut from LXGW
//! WenKai Lite, and Stone and Timber's room numbers and notes, cut from Barlow Condensed Bold and
//! Fira Sans Regular. Each committed cut is named as `platform` names it, renamed where its source
//! reserves its name, Latin only, and is the file `platform` checks; Lex Gwyndor rebuilds byte for
//! byte from the pinned source; a source with another hash is refused.

use std::path::{Path, PathBuf};

use fantasymapcraft_pack::Sha256;
use packtool::font;
use skrifa::MetadataProvider;
use skrifa::raw::{FontRef, TableProvider};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn committed(face: &font::Face) -> Vec<u8> {
    std::fs::read(repo().join(face.committed())).unwrap()
}

/// Its names say Lex Gwyndor and no reserved name, both copyright notices are kept, it maps
/// nothing outside the Latin script, punctuation and currency yet every letter of the Latin blocks, and it keeps its layout tables.
#[test]
fn the_committed_lex_gwyndor_is_renamed_and_latin_only() {
    let bytes = committed(&font::LEX_GWYNDOR);
    font::check(&font::LEX_GWYNDOR, &bytes).unwrap();
    let face = FontRef::new(&bytes).unwrap();
    let charmap = face.charmap();
    // Every printable letter and sign of the blocks; the source has no soft hyphen (U+00AD), an
    // invisible break hint labels do not use.
    let latin = (0x21..=0x7E)
        .chain((0xA1..=0xFF).filter(|&c| c != 0xAD))
        .chain(0x100..=0x24F) // Latin Extended-A and -B
        .chain(0x1E00..=0x1EFF) // Latin Extended Additional (Vietnamese among others)
        .chain([0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x2026, 0x20AC, 0x0301, 0x0323]);
    let missing: Vec<char> = latin.filter_map(char::from_u32).filter(|&c| charmap.map(c).is_none()).collect();
    assert!(missing.is_empty(), "the cut lacks {missing:?}");
    assert!(charmap.map('中').is_none(), "a Han character survived the cut");
    assert!(face.gpos().is_ok() && face.gsub().is_ok(), "the cut keeps its kerning and substitutions");
    licensed(&font::LEX_GWYNDOR);
}

/// The licence text beside `face`'s cut is the one pinned, whole (review of #893).
fn licensed(face: &font::Face) {
    let text = std::fs::read(repo().join(face.licence)).unwrap();
    assert_eq!(Sha256::of(&text).to_string(), face.licence_sha256, "{} is the pinned licence text", face.licence);
}

/// `bytes` with the first `from` written as `to` (UTF-16, as a Windows name record stores it), which must be found.
fn renamed(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let utf16 = |t: &str| t.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
    let (from, to) = (utf16(from), utf16(to));
    assert_eq!(from.len(), to.len());
    let at = bytes.windows(from.len()).position(|w| w == from).expect("the text is in the name table");
    let mut out = bytes.to_vec();
    out[at..at + to.len()].copy_from_slice(&to);
    out
}

/// A cut whose copyright or licence records differ by a word from its source's is refused (review of #893).
#[test]
fn a_cut_that_changes_its_copyright_or_licence_record_is_refused() {
    let bytes = committed(&font::NOTES);
    font::check(&font::NOTES, &bytes).unwrap();
    for (from, to) in [("2012-2018", "2012-2019"), ("Reserved", "Reversed"), ("version 1.1", "version 2.0"), ("scripts.sil", "scripts.xyz")] {
        let changed = renamed(&bytes, from, to);
        assert!(font::check(&font::NOTES, &changed).is_err(), "{from} made {to} is refused");
    }
}

/// The committed cut is what `font lex-gwyndor` makes from the pinned source today. Needs the
/// craft-fonts checkout `CRAFT_FONTS_DIR` names; without one it says so on standard error, and
/// fails when `CRAFT_FONTS_REQUIRED=1` (as the platform's font build does).
#[test]
fn the_committed_lex_gwyndor_rebuilds_from_craft_fonts() {
    let face = &font::LEX_GWYNDOR;
    let Some(source) = font::source(face) else {
        assert!(std::env::var("CRAFT_FONTS_REQUIRED").as_deref() != Ok("1"), "CRAFT_FONTS_REQUIRED=1 but CRAFT_FONTS_DIR is not set");
        eprintln!("skipped: CRAFT_FONTS_DIR is not set, so the cut cannot be rebuilt");
        return;
    };
    let cut = font::cut(face, &source.unwrap()).unwrap();
    assert!(cut == committed(face), "{} is not the cut of the pinned source; run `fantasymapcraft-packtool font lex-gwyndor`", face.committed());
}

/// A checkout whose manifest line or bytes are not the pinned LXGW WenKai Lite is refused before
/// anything is cut.
#[test]
fn a_source_other_than_the_pinned_one_is_refused() {
    let dir = std::env::temp_dir().join(format!("packtool-font-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    std::fs::write(dir.join("face.ttf"), b"not the face").unwrap();
    let face = &font::LEX_GWYNDOR;
    let font::Source::CraftFonts { manifest, .. } = face.source else { panic!("Lex Gwyndor comes from craft-fonts") };
    let line = |sha: &str| format!("LXGW WenKai Lite | Regular | face.ttf | Hani | OFL-1.1 | OFL.txt | {sha} | https://example.com\n");
    std::fs::write(dir.join(manifest), line(&"0".repeat(64))).unwrap();
    assert!(font::source_in(face, &dir).is_err(), "another hash in the manifest");
    std::fs::write(dir.join(manifest), line(face.sha256)).unwrap();
    assert!(font::source_in(face, &dir).is_err(), "the pinned hash in the manifest, other bytes in the file");
    let _ = std::fs::remove_dir_all(&dir);
    // An upstream file must have its face's pinned hash, and a face from craft-fonts takes no file.
    assert!(font::source_upstream(&font::NOTES, b"not the face".to_vec()).is_err(), "another upstream file");
    assert!(font::source_upstream(face, Vec::new()).is_err(), "a file for a face cut from craft-fonts");
}

/// Stone and Timber's faces (D264): each committed cut passes the face's check (its name is
/// `platform`'s, no reserved name or trademark record is left, its copyright notices are kept, no
/// code point outside the Latin blocks), sets every letter of Basic Latin and Latin-1, keeps its
/// kerning, and ships its licence text, which carries its copyright line and the OFL.
#[test]
fn stone_and_timbers_faces_are_latin_only_named_as_platform_names_them_and_licensed() {
    for (face, holder) in [(&font::BARLOW_CONDENSED, "The Barlow Project Authors"), (&font::NOTES, "The Mozilla Foundation")] {
        let bytes = committed(face);
        font::check(face, &bytes).unwrap_or_else(|e| panic!("{}: {e:?}", face.id));
        let font = FontRef::new(&bytes).unwrap();
        let charmap = font.charmap();
        let missing: Vec<char> =
            (0x21..=0x7E).chain((0xA1..=0xFF).filter(|&c| c != 0xAD)).filter_map(char::from_u32).filter(|&c| charmap.map(c).is_none()).collect();
        assert!(missing.is_empty(), "{} lacks {missing:?}", face.id);
        assert!(charmap.map('Ж').is_none() && charmap.map('Ω').is_none(), "{}: Cyrillic or Greek survived the cut", face.id);
        assert!(font.gpos().is_ok(), "{} keeps its kerning", face.id);
        licensed(face);
        let licence = std::fs::read_to_string(repo().join(face.licence)).unwrap();
        assert!(licence.contains("SIL OPEN FONT LICENSE Version 1.1"), "{}", face.licence);
        assert!(licence.lines().next().is_some_and(|l| l.to_lowercase().contains("copyright") && l.contains(holder)), "{}", face.licence);
    }
    // Barlow reserves no name and keeps its own; Fira Sans reserves "Fira" and its cut is renamed.
    assert_eq!(font::BARLOW_CONDENSED.family(), font::BARLOW_CONDENSED.name);
    assert!(!font::NOTES.family().contains("Fira"));
}

/// Each face's entry in `platform`'s `KEPT_FACES` is the committed cut: its SHA-256 is the file's,
/// and the file's family and style are the entry's, so a font build compiles in what the looks name.
#[test]
fn platform_names_each_kept_face_as_its_committed_cut_does() {
    assert_eq!(font::FACES.len(), font::faces::KEPT_FACES.len(), "a face of platform's list has no cut here");
    for face in font::FACES {
        let bytes = committed(face);
        assert_eq!(fantasymapcraft_pack::Sha256::of(&bytes).to_string(), face.committed_sha256(), "{}", face.committed());
        let font = FontRef::new(&bytes).unwrap();
        let name = font.name().unwrap();
        let record = |id: u16| {
            name.name_record()
                .iter()
                .find(|r| r.name_id().to_u16() == id && r.platform_id() == 3)
                .and_then(|r| r.string(name.string_data()).ok())
                .map(|s| s.chars().collect::<String>())
        };
        assert_eq!((record(1).as_deref(), record(2).as_deref()), (Some(face.family()), Some(face.style())), "{}", face.committed());
    }
}
