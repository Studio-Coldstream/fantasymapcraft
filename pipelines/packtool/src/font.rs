//! The faces kept in this repository (D257, D264): Latin-only cuts of OFL-1.1 faces, each one a
//! [`Face`] of [`FACES`], made by the `font NAME` command.
//!
//! - **Lex Gwyndor** ([`LEX_GWYNDOR`]), the Pencil looks' hand-lettered face: LXGW WenKai Lite
//!   Regular v1.530 (built on Klee One), read from the craft-fonts checkout.
//! - **Barlow Condensed Bold** ([`BARLOW_CONDENSED`]), Stone and Timber's room numbers: Barlow
//!   Condensed Bold v1.422, from its upstream release file.
//! - **The notes face** ([`NOTES`]), Stone and Timber's notes: Fira Sans Regular v4.301, from its
//!   upstream file.
//!
//! **Names.** A cut is a Modified Version under the OFL. Where the source reserves a font name
//! ([`Face::reserved`]: LXGW's names, and "Fira", which Fira Sans's copyright record reserves), the
//! cut takes a name of its own; Barlow reserves none and keeps its name. Either way a cut's name is
//! the one `platform`'s `KEPT_FACES` gives (this module reads it from there, [`faces`]), so a
//! rename is one change there and a new cut. The `name` table names the cut in every record that
//! names the font, drops the localised records and every record not kept (the trademark record
//! among them), keeps the copyright notices and the licence description and URL, and says in its
//! version and description strings that it is a modified version, a Latin subset of its source.
//! The full licence text ships beside it ([`Face::licence`]), the upstream `OFL.txt` unchanged.
//!
//! **What is kept** ([`KEPT`]): the whole Latin script the face covers (Basic Latin, Latin-1
//! Supplement, Latin Extended-A and -B, Latin Extended Additional, with Spacing Modifier Letters
//! and Combining Diacritical Marks for letters written with marks), General Punctuation (dashes,
//! curly quotes, ellipsis and the rest) and Currency Symbols, whatever of them the face has; the
//! `.notdef` glyph with its outline; every glyph the kept layout features reach from those
//! (fontations' subsetter `skera` closes over GSUB), and GSUB, GPOS (kerning), `cmap`, the metrics
//! and the glyph names for what is kept. Glyphs are renumbered.
//!
//! **Reproducible.** A source is refused unless its bytes have the pinned SHA-256
//! ([`Face::sha256`]; for Lex Gwyndor its craft-fonts manifest line too); [`cut`] is a pure function
//! of those bytes, so a committed cut rebuilds byte for byte (`font NAME --check`;
//! `packtool/it::font::the_committed_lex_gwyndor_rebuilds_from_craft_fonts`, which needs the
//! craft-fonts checkout; the other sources are not in any checkout, so their rebuild is run by
//! hand with the upstream file).

use std::path::Path;

use fantasymapcraft_pack::Sha256;
use skera::{Plan, SubsetFlags};
use skrifa::MetadataProvider;
use skrifa::raw::collections::IntSet;
use skrifa::raw::types::{GlyphId, NameId, Tag};
use skrifa::raw::{FontRef, TableProvider};

use crate::Error;

#[path = "../../../crates/platform/src/label_font_hashes.rs"]
pub mod faces;

/// Where a source face comes from.
#[derive(Clone, Copy, Debug)]
pub enum Source {
    /// The craft-fonts checkout `CRAFT_FONTS_DIR` names: the face `family` of `manifest`.
    CraftFonts { manifest: &'static str, family: &'static str },
    /// A release file of the upstream repository, given to `font NAME --source FILE`.
    Upstream { file: &'static str },
}

/// A face kept here, cut from its source (see the [module](self) docs).
#[derive(Clone, Copy, Debug)]
pub struct Face {
    /// The command's name for it (`font NAME`).
    pub id: &'static str,
    /// Its entry in [`faces::KEPT_FACES`], which gives its name, style, hash and file.
    pub at: usize,
    /// The cut's own revision: a change to what [`cut`] makes is a new one (and a new file hash).
    pub cut: u32,
    pub source: Source,
    /// The source file's SHA-256.
    pub sha256: &'static str,
    /// The source's family, as its name table gives it, and its version.
    pub name: &'static str,
    pub version: &'static str,
    /// The upstream repository.
    pub upstream: &'static str,
    /// The manufacturer record (name id 8).
    pub made_by: &'static str,
    /// The description record's (name id 10) last sentences: what it is built on, why it is named
    /// as it is.
    pub about: &'static str,
    /// The names the source reserves (OFL Reserved Font Names): none may name the cut.
    pub reserved: &'static [&'static str],
    /// The source's copyright and licence records, which the cut keeps word for word (review of #893).
    pub notices: Notices,
    /// The licence text beside the cut, from the repository root: the upstream `OFL.txt`, unchanged.
    pub licence: &'static str,
    /// Its SHA-256, so a licence text cut short or changed is refused (review of #893).
    pub licence_sha256: &'static str,
}

/// A face's notices, as its source's `name` table gives them: every record of each id carries its text exactly.
#[derive(Clone, Copy, Debug)]
pub struct Notices {
    /// The copyright notice (name id 0), with any Reserved Font Name it declares.
    pub copyright: &'static str,
    /// The licence description (name id 13).
    pub licence: &'static str,
    /// The licence's address (name id 14).
    pub licence_url: &'static str,
}

impl Notices {
    /// Each record id and the text it must carry.
    pub fn records(&self) -> [(u16, &'static str); 3] {
        [(0, self.copyright), (13, self.licence), (14, self.licence_url)]
    }
}

/// Lex Gwyndor (D257).
pub const LEX_GWYNDOR: Face = Face {
    id: "lex-gwyndor",
    at: 0,
    cut: 2,
    source: Source::CraftFonts { manifest: "fonts/simplified-chinese-manifest.txt", family: "LXGW WenKai Lite" },
    sha256: "f799a538a3355877e597a0ae04050e897932c9ae7689eb9227c2953c5dd549ea",
    name: "LXGW WenKai Lite",
    version: "1.530",
    upstream: "https://github.com/lxgw/LxgwWenKai-Lite",
    made_by: "FantasyMapCraft contributors, from the work of LXGW and Fontworks Inc.",
    about: "LXGW WenKai Lite is built on Klee One. Renamed as the SIL Open Font License 1.1 asks of a Modified \
            Version, since the original's names are reserved.",
    reserved: &["LXGW", "霞鹜", "霞鶩", "落霞孤鹜", "落霞孤鶩"],
    notices: Notices {
        copyright: "Copyright 2021-2026 LXGW (https://github.com/lxgw/LxgwWenKai-Lite), with Reserved Font Name '霞鹜', '霞鶩', \
                    '落霞孤鹜', '落霞孤鶩' and 'LXGW'.\nCopyright 2020 The Klee Project Authors (https://github.com/fontworks-fonts/Klee)",
        licence: "This Font Software is licensed under the SIL Open Font License, Version 1.1. This license is available with a \
                  FAQ at: https://openfontlicense.org",
        licence_url: "https://openfontlicense.org",
    },
    licence: "crates/platform/fonts/lex-gwyndor/OFL.txt",
    licence_sha256: "0333a85fe077b6849f8e417acc44e8bd879442ceb681e271acf93e2d57fd4e2e",
};

/// Barlow Condensed Bold (D264): Stone and Timber's room numbers.
pub const BARLOW_CONDENSED: Face = Face {
    id: "barlow-condensed",
    at: 1,
    cut: 1,
    source: Source::Upstream { file: "https://github.com/jpt/barlow/blob/697600fcece1685b0ba409eb82868546def9a84e/fonts/ttf/BarlowCondensed-Bold.ttf" },
    sha256: "e4fd0ebbc8b4346229f5c409f34e052b5e0d7fbcb7a7c4c30f7c5d334b4953b2",
    name: "Barlow Condensed",
    version: "1.422",
    upstream: "https://github.com/jpt/barlow",
    made_by: "FantasyMapCraft contributors, from the work of Tribby Type",
    about: "Its name is kept: the original reserves no font name.",
    reserved: &[],
    notices: Notices {
        copyright: "Copyright 2017 The Barlow Project Authors (https://github.com/jpt/barlow)",
        licence: "This Font Software is licensed under the SIL Open Font License, Version 1.1. This license is available with a \
                  FAQ at: http://scripts.sil.org/OFL",
        licence_url: "http://scripts.sil.org/OFL",
    },
    licence: "crates/platform/fonts/barlow-condensed/OFL.txt",
    licence_sha256: "186d750eb496a4c17a76385f82be6aea2ac1cf2de074a811d63786cf374ea73f",
};

/// The notes face (D264): Stone and Timber's notes, cut from Fira Sans Regular.
pub const NOTES: Face = Face {
    id: "battle-notes",
    at: 2,
    cut: 1,
    source: Source::Upstream {
        file: "https://github.com/bBoxType/FiraSans/blob/f54eeb3124c63fe9b5bcd36d09d1cd46788cd15e/Fira_Sans_4_3/Fonts/Fira_Sans_TTF_4301/Normal/Roman/FiraSans-Regular.ttf",
    },
    sha256: "43c240a110cf888686d13cd17400fd0ca376ce55656150e52abff95f67a9532e",
    name: "Fira Sans",
    version: "4.301",
    upstream: "https://github.com/bBoxType/FiraSans",
    made_by: "FantasyMapCraft contributors, from the work of bBox Type GmbH, Carrois Corporate GbR and Edenspiekermann AG",
    about: "Renamed as the SIL Open Font License 1.1 asks of a Modified Version, since the original's name is \
            reserved.",
    reserved: &["Fira"],
    notices: Notices {
        copyright: "Digitized data copyright 2012-2018, The Mozilla Foundation and Telefonica S.A., bBox Type GmbH and Carrois \
                    Corporate GbR, with Reserved Font Name \"Fira\"",
        licence: "Licensed under the Open Font License, version 1.1 or later",
        licence_url: "http://scripts.sil.org/OFL",
    },
    licence: "crates/platform/fonts/battle-notes/OFL.txt",
    licence_sha256: "e1b302b6eac8d0cdbc7786f84fb4fa953d8be4db37613789c1a06adb57d33222",
};

/// Every face kept here.
pub const FACES: &[Face] = &[LEX_GWYNDOR, BARLOW_CONDENSED, NOTES];

impl Face {
    /// The face `id` names (`font NAME`).
    pub fn named(id: &str) -> Option<&'static Face> {
        FACES.iter().find(|f| f.id == id)
    }

    fn kept(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        faces::KEPT_FACES.get(self.at).copied().unwrap_or(("", "", "", ""))
    }

    /// The cut's family name, as `platform` gives it.
    pub fn family(&self) -> &'static str {
        self.kept().0
    }

    /// Its one style.
    pub fn style(&self) -> &'static str {
        self.kept().1
    }

    /// Its PostScript name: the family without spaces, a hyphen and the style.
    pub fn postscript(&self) -> String {
        format!("{}-{}", self.family().replace(' ', ""), self.style())
    }

    /// The SHA-256 `platform` expects of the committed cut.
    pub fn committed_sha256(&self) -> &'static str {
        self.kept().2
    }

    /// The committed cut, from the repository root, which `platform` compiles into font builds.
    pub fn committed(&self) -> String {
        format!("crates/platform/{}", self.kept().3)
    }

    /// What the cut is, in its version and description strings.
    fn modified(&self) -> String {
        format!("a modified version of {} v{} ({}), its Latin letters and punctuation only", self.name, self.version, self.upstream)
    }
}

/// The Unicode blocks kept (see the [module](self) docs), inclusive.
pub const KEPT: &[(u32, u32)] = &[
    (0x0020, 0x007E), // Basic Latin, printable
    (0x00A0, 0x00FF), // Latin-1 Supplement, printable
    (0x0100, 0x017F), // Latin Extended-A
    (0x0180, 0x024F), // Latin Extended-B
    (0x02B0, 0x02FF), // Spacing Modifier Letters
    (0x0300, 0x036F), // Combining Diacritical Marks
    (0x1E00, 0x1EFF), // Latin Extended Additional
    (0x2000, 0x206F), // General Punctuation
    (0x20A0, 0x20CF), // Currency Symbols
];

/// English (United States), the one language the cut's names are in.
const EN_US: u16 = 0x0409;
/// Windows platform, Unicode BMP encoding.
const WINDOWS: (u16, u16) = (3, 1);

/// The `name` records the cut keeps from the source as they are: copyright (0), designer (9),
/// designer URL (12), licence description (13) and licence URL (14).
const KEPT_NAMES: &[u16] = &[0, 9, 12, 13, 14];

/// The `name` records the cut of `face` writes: (name id, text).
pub fn names(face: &Face) -> Vec<(u16, String)> {
    let (family, style, postscript, cut, version) = (face.family(), face.style(), face.postscript(), face.cut, face.version);
    let modified = face.modified();
    vec![
        (1, family.to_owned()),
        (2, style.to_owned()),
        (3, format!("{version};cut {cut};{postscript}")),
        (4, format!("{family} {style}")),
        (5, format!("Version {version}; cut {cut}: {modified}")),
        (6, postscript),
        (8, face.made_by.to_owned()),
        (10, format!("{family} is {modified}. {}", face.about)),
        (16, family.to_owned()),
        (17, style.to_owned()),
    ]
}

fn font_err(what: impl std::fmt::Display) -> Error {
    Error::Font(what.to_string())
}

/// The bytes of `bytes` when they have `face`'s pinned SHA-256 ([`Face::sha256`]); `what` names them.
fn pinned(face: &Face, what: &str, bytes: Vec<u8>) -> Result<Vec<u8>, Error> {
    let got = Sha256::of(&bytes).to_string();
    if got != face.sha256 {
        return Err(font_err(format!("{what} has the SHA-256 {got}, not {}", face.sha256)));
    }
    Ok(bytes)
}

/// `face`'s source from the craft-fonts checkout at `dir`, refused unless its manifest line and its
/// bytes both have [`Face::sha256`], or unless `face` comes from craft-fonts at all.
pub fn source_in(face: &Face, dir: &Path) -> Result<Vec<u8>, Error> {
    let Source::CraftFonts { manifest, family } = face.source else {
        return Err(font_err(format!("{} is not cut from craft-fonts: give its upstream file with --source", face.id)));
    };
    let fonts = craft_fonts::load_manifest(dir, manifest).map_err(|e| font_err(format!("{}: {e}", dir.display())))?;
    let style = face.style();
    let (entry, bytes) = fonts
        .into_iter()
        .find(|(e, _)| e.family == family && e.style == style)
        .ok_or_else(|| font_err(format!("{manifest} in {} lists no {family} {style}", dir.display())))?;
    if entry.sha256 != face.sha256 {
        return Err(font_err(format!("{manifest} gives {family} {style} the SHA-256 {}, not {}", entry.sha256, face.sha256)));
    }
    pinned(face, &entry.file, bytes)
}

/// [`source_in`] the checkout `CRAFT_FONTS_DIR` names; `None` when it is not set.
pub fn source(face: &Face) -> Option<Result<Vec<u8>, Error>> {
    let dir = std::env::var_os(craft_fonts::DIR_ENV)?;
    Some(source_in(face, Path::new(&dir)))
}

/// `face`'s source from `bytes`, the upstream release file ([`Source::Upstream`]), refused unless
/// they have [`Face::sha256`].
pub fn source_upstream(face: &Face, bytes: Vec<u8>) -> Result<Vec<u8>, Error> {
    let Source::Upstream { file } = face.source else {
        return Err(font_err(format!("{} is cut from the craft-fonts checkout CRAFT_FONTS_DIR names, not from a file", face.id)));
    };
    pinned(face, file, bytes)
}

/// The cut of `face` from `source` (see the [module](self) docs): the same bytes for the same source.
pub fn cut(face: &Face, source: &[u8]) -> Result<Vec<u8>, Error> {
    let font = FontRef::new(source).map_err(|e| font_err(format!("the source face: {e}")))?;
    let mut unicodes = IntSet::<u32>::empty();
    for &(first, last) in KEPT {
        unicodes.insert_range(first..=last);
    }
    let mut gids = IntSet::<GlyphId>::empty();
    gids.insert(GlyphId::NOTDEF);
    let drop_tables: IntSet<Tag> = skera::DEFAULT_DROP_TABLES.iter().copied().collect();
    let name_ids: IntSet<NameId> = KEPT_NAMES.iter().map(|&id| NameId::new(id)).collect();
    let languages: IntSet<u16> = [EN_US].into_iter().collect();
    let flags = SubsetFlags::SUBSET_FLAGS_NOTDEF_OUTLINE | SubsetFlags::SUBSET_FLAGS_GLYPH_NAMES;
    let mut plan = Plan::new(&gids, &unicodes, &font, flags, &drop_tables, &IntSet::all(), &IntSet::all(), &name_ids, &languages);
    for (id, text) in names(face) {
        plan.override_name_table(NameId::new(id), WINDOWS.0, WINDOWS.1, EN_US, Some(&text)).map_err(font_err)?;
    }
    let out = skera::subset_font(&font, &plan).map_err(|e| font_err(format!("cutting the face: {e}")))?;
    check(face, &out)?;
    Ok(out)
}

/// Every `name` record of the cut of `face` that names the font gives its name ([`Face::family`])
/// and no reserved name; its copyright and licence records ([`Face::notices`]) are there, each word for
/// word; no trademark record is left; no code point outside [`KEPT`].
pub fn check(face: &Face, bytes: &[u8]) -> Result<(), Error> {
    let font = FontRef::new(bytes).map_err(|e| font_err(format!("the cut: {e}")))?;
    let name = font.name().map_err(|e| font_err(format!("the cut's name table: {e}")))?;
    let mut found = [false; 3];
    for record in name.name_record() {
        let text = record.string(name.string_data()).map(|s| s.chars().collect::<String>()).unwrap_or_default();
        let id = record.name_id().to_u16();
        for (k, (notice, wanted)) in face.notices.records().into_iter().enumerate() {
            if id == notice {
                if text != wanted {
                    return Err(font_err(format!("the cut's name record {id} is {text:?}, not the source's {wanted:?}")));
                }
                found[k] = true;
            }
        }
        // The names that name the font: family, style, unique id, full name, PostScript name and
        // the typographic, WWS, variations and sample names.
        let names_the_font = matches!(id, 1..=4 | 6 | 16..=22 | 25);
        if names_the_font && face.reserved.iter().any(|r| text.contains(r)) {
            return Err(font_err(format!("name record {id} carries a reserved name: {text:?}")));
        }
        if matches!(id, 1 | 16) && text != face.family() {
            return Err(font_err(format!("name record {id} is {text:?}, not {:?}", face.family())));
        }
        if id == 7 {
            return Err(font_err(format!("the cut keeps the source's trademark record: {text:?}")));
        }
    }
    for ((id, wanted), kept) in face.notices.records().into_iter().zip(found) {
        if !kept {
            return Err(font_err(format!("the cut lost name record {id}, {wanted:?}")));
        }
    }
    let mut outside = Vec::new();
    for (c, _) in font.charmap().mappings() {
        if !KEPT.iter().any(|&(a, b)| (a..=b).contains(&c)) {
            outside.push(c);
        }
    }
    if !outside.is_empty() {
        return Err(font_err(format!("the cut maps code points outside the kept blocks: {outside:x?}")));
    }
    Ok(())
}
