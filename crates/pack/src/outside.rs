//! Pack format 3: packs made by others (docs/pack-format.md). Their files read into the same [`Look`], [`Palette`], [`Theme`],
//! [`PaperPreset`] and [`Symbol`] as our own packs', held to more: a stranger's file is refused for whatever this program would
//! take and not draw, so that nobody believes in something that is not there.
//!
//! **What a pack is, before anything else** ([`head`]). `pack.toml` says in its first five fields what the pack is and which format it is in, in
//! every format there will be, so that one made for a later program is told as that and not as damaged.
//!
//! **What format 3 asks beyond formats 1 and 2**, which our own packs stay in: ids in parts, a pack's with its maker's name first; texts that a
//! person can read on one line; slots whose first word this program knows ([`FIRST_WORDS`]); the palette of the pack's symbols by name;
//! and no field that is not drawn, each refused by its name ([`PackError::NotYet`]).

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::check::{bounded, bounded_map, bounded_str, bounded_text, count};
use crate::manifest::MAX_LICENCE;
use crate::pack::{read_toml, shown};
use crate::symbol::Geometry;
use crate::{
    FontRef, ItemId, LabelClass, Look, Manifest, Mode, Pack, PackError, PackId, PackKey, Paint, Role, Sha256, SlotId, Style, StyleKey, SymbolSet, TextCase,
    TextStyle, Theme,
};

/// The first format of packs made by others; our own are in those before it.
pub const OUTSIDE_FORMAT: u32 = 3;
/// The longest id of a pack made by others, in bytes: a brush's name after it still fits in [`MAX_ID`].
pub const MAX_OUTSIDE_ID: usize = 40;
/// The recipe a sheet of paper from such a pack is drawn by: the one this program makes new sheets with.
pub const PAPER_RECIPE: u32 = 10;
/// The path of the record of a pack's earlier versions.
pub const HISTORY_PATH: &str = "history.toml";
/// The longest `needs`, in bytes.
const MAX_NEEDS: usize = 16;
/// The most characters of a text that is shown in a refusal.
const SHOWN: usize = 64;

/// The first word of a slot, and the kinds of map things of it are drawn for (docs/pack-format.md §4.4). What a program does with a thing goes by
/// it: its group in the lists, its layer, what a colour given to it paints.
pub const FIRST_WORDS: &[(&str, &[Mode])] = &[
    ("landmark", &[Mode::World]),
    ("opening", &[Mode::Battle]),
    ("ornament", &[Mode::World, Mode::City]),
    ("prop", &[Mode::Battle]),
    ("settlement", &[Mode::World]),
    ("terrain", &[Mode::World]),
    ("town", &[Mode::City]),
    ("tree", &[Mode::World]),
];

/// The names some systems take for a device, which no folder may have.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// The fields of our own packs' files that one made by others cannot have: nothing would be drawn by them, or not all that they say.
const NOT_IN_PACK: &[&str] = &["dependencies"];
const NOT_IN_LOOK: &[&str] = &["paper"];
const NOT_IN_THEME: &[&str] = &["extends", "fills", "line_classes", "lines", "ornaments", "treatments"];

/// What a pack says it is, whatever format it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub format: u32,
    /// The first program that reads the format, by the pack's own word.
    pub needs: Option<String>,
    /// Shown, and gone by nothing: checked only once the format is known.
    pub id: String,
    pub version: u32,
    pub name: String,
}

/// Reads what `pack.toml` says of the pack in every format, passing over all else. Refused when it is no TOML or has no `format`; the other
/// four are for the words of a message, and are left empty where they are not what they should be.
pub fn head(pack_toml: &[u8], max: u64) -> Result<Head, PackError> {
    let table: toml::Table = read_toml("pack.toml", pack_toml, max)?;
    let number = |key: &str| table.get(key).and_then(toml::Value::as_integer);
    // A stranger's words, for a message: without what cannot be written, and cut.
    let words = |key: &str, max: usize| -> String {
        let text = table.get(key).and_then(toml::Value::as_str).unwrap_or_default();
        text.trim().chars().filter(|c| !fantasymapcraft_base::unwritable(*c)).take(max).collect()
    };
    let format = number("format").ok_or_else(|| PackError::Parse { entry: "pack.toml".into(), detail: "it has no `format`".into() })?;
    let needs = words("needs", MAX_NEEDS + 1);
    let version = |s: &str| s.len() <= MAX_NEEDS && s.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    Ok(Head {
        // Below any there was it is none, and past any there will be as good as the greatest.
        format: u32::try_from(format.max(0)).unwrap_or(u32::MAX),
        needs: version(&needs).then_some(needs),
        id: words("id", SHOWN),
        version: number("version").and_then(|v| u32::try_from(v).ok()).unwrap_or_default(),
        name: words("name", SHOWN),
    })
}

/// How the drawings of a pack came about, by the pack's own word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Made {
    Hand,
    /// By a program a person wrote.
    Code,
    /// A language model wrote the drawing, or the program.
    Llm,
    /// By an image model, or traced from its picture.
    ImageModel,
    Mixed,
}

/// What a person calls a kind of thing, and words it is found by too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotName {
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_words")]
    pub words: Vec<String>,
}

bounded_str!(text, "text", 1024);
bounded_str!(licence, "licence", MAX_LICENCE);

/// A text of a list, bounded as it is read.
struct Bounded(String);
impl<'de> Deserialize<'de> for Bounded {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        bounded_text(d, "text", 1024).map(Bounded)
    }
}
fn max_words<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(bounded::<D, Bounded>(d, "words", 16)?.into_iter().map(|b| b.0).collect())
}
fn max_authors<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(bounded::<D, Bounded>(d, "authors", 16)?.into_iter().map(|b| b.0).collect())
}
fn max_modes<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Mode>, D::Error> {
    bounded(d, "modes", 3)
}
fn max_slots<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<SlotId>, D::Error> {
    bounded(d, "area_slots", 1024)
}
fn max_palettes<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<Mode, ItemId>, D::Error> {
    bounded_map(d, "symbol_palettes", 3)
}
fn max_sizes<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<SlotId, u32>, D::Error> {
    bounded_map(d, "sizes", 1024)
}
fn max_kept<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<SlotId, SlotId>, D::Error> {
    bounded_map(d, "kept_slots", 1024)
}
fn max_names<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<SlotId, SlotName>, D::Error> {
    bounded_map(d, "slot_names", 1024)
}

/// `pack.toml` of format 3 as written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutsideManifest {
    pub format: u32,
    pub id: PackId,
    pub version: u32,
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "max_authors")]
    pub authors: Vec<String>,
    #[serde(deserialize_with = "licence")]
    pub licence: String,
    pub made: Made,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "some_text")]
    pub note: Option<String>,
    #[serde(deserialize_with = "max_modes")]
    pub modes: Vec<Mode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_slots")]
    pub area_slots: Vec<SlotId>,
    /// From a kind of map to the palette that paints the pack's symbols of it where a map's look does not.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "max_palettes")]
    pub symbol_palettes: BTreeMap<Mode, ItemId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "max_kept")]
    pub kept_slots: BTreeMap<SlotId, SlotId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "max_sizes")]
    pub sizes: BTreeMap<SlotId, u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "max_names")]
    pub slot_names: BTreeMap<SlotId, SlotName>,
}

fn some_text<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    text(d).map(Some)
}

/// What a pack made by others says of itself beyond a [`Manifest`]. Nobody has checked any of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    pub authors: Vec<String>,
    pub made: Made,
    pub note: Option<String>,
    pub symbol_palettes: BTreeMap<Mode, ItemId>,
    pub slot_names: BTreeMap<SlotId, SlotName>,
    /// Of its looks, those that say which of our packs a new map in them takes first what this one has not from.
    pub filled_by: BTreeMap<ItemId, PackId>,
    /// What is the same in its earlier versions.
    pub history: History,
}

/// `Ok` if `s` is a text of 1 to `max` characters that a person can read on one line.
fn readable(field: &'static str, s: &str, max: u64) -> Result<(), PackError> {
    count(field, s.chars().count(), 1, max)?;
    if s.trim().is_empty() || s.chars().any(fantasymapcraft_base::unwritable) { Err(PackError::Unreadable { field }) } else { Ok(()) }
}

/// `Ok` if `id` is one of parts with a dot between them, none empty nor beginning with a dash.
fn parted(id: &str) -> Result<(), PackError> {
    if id.split('.').all(|part| !part.is_empty() && !part.starts_with('-')) { Ok(()) } else { Err(PackError::BadParts { id: id.to_owned() }) }
}

/// `Ok` if `id` is a pack's made by others: its maker's name, a dot and the pack's own.
pub fn check_pack_id(id: &PackId) -> Result<(), PackError> {
    parted(id.as_str())?;
    let bad = || PackError::BadPackId { id: id.to_string() };
    let (maker, _) = id.as_str().split_once('.').ok_or_else(bad)?;
    let port = |s: &str| ["com", "lpt"].iter().any(|p| s.strip_prefix(p).is_some_and(|n| matches!(n.as_bytes(), [b'0'..=b'9'])));
    if id.as_str().len() > MAX_OUTSIDE_ID || DEVICES.contains(&maker) || port(maker) { Err(bad()) } else { Ok(()) }
}

/// `Ok` if `slot` begins with a word this program knows, for one of `modes` at the least.
fn check_slot(slot: &SlotId, modes: &[Mode]) -> Result<(), PackError> {
    parted(slot.as_str())?;
    let known = slot.as_str().split_once('.').and_then(|(first, _)| FIRST_WORDS.iter().find(|(word, _)| *word == first));
    if known.is_some_and(|(_, of)| modes.iter().any(|m| of.contains(m))) { Ok(()) } else { Err(PackError::UnknownSlot { slot: slot.to_string() }) }
}

impl OutsideManifest {
    /// The manifest and what else the pack says of itself, each checked on its own; what it says of its files is [`check`]'s, and its looks and history come to it later.
    pub(crate) fn split(self) -> Result<(Manifest, About), PackError> {
        check_pack_id(&self.id)?;
        readable("name", &self.name, 64)?;
        count("authors", self.authors.len(), 1, 16)?;
        self.authors.iter().try_for_each(|a| readable("authors", a, 64))?;
        if let Some(note) = &self.note {
            readable("note", note, 200)?;
        }
        for name in self.slot_names.values() {
            readable("slot_names", &name.name, 64)?;
            count("words", name.words.len(), 0, 16)?;
            name.words.iter().try_for_each(|w| readable("words", w, 32))?;
        }
        let manifest = Manifest {
            format: self.format,
            id: self.id,
            version: self.version,
            name: self.name,
            licence: self.licence,
            modes: self.modes,
            area_slots: self.area_slots,
            kept_slots: self.kept_slots,
            sizes: self.sizes,
            dependencies: Vec::new(),
        };
        manifest.validate()?;
        let about = About {
            authors: self.authors,
            made: self.made,
            note: self.note,
            symbol_palettes: self.symbol_palettes,
            slot_names: self.slot_names,
            filled_by: BTreeMap::new(),
            history: History::default(),
        };
        Ok((manifest, about))
    }
}

fn max_same<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ItemId>, D::Error> {
    bounded(d, "symbols", 1024)
}
fn max_earlier<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Earlier>, D::Error> {
    bounded(d, "earlier", 256)
}

/// One earlier content of the pack, and which of its drawings are those here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Earlier {
    pub version: u32,
    #[serde(with = "crate::ledger::hex_hash")]
    pub content_hash: [u8; 32],
    /// The pack's symbols that are the same drawing there; sorted, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_same")]
    pub same: Vec<ItemId>,
    /// Those drawn anew that are meant to take the place of the one of their id there; sorted, each once, none of them in `same`.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_same")]
    pub in_place_of: Vec<ItemId>,
}

/// `history.toml`: by version and then hash, each once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_earlier")]
    pub earlier: Vec<Earlier>,
}

impl History {
    fn check(&self, version: u32, has: impl Fn(&ItemId) -> bool) -> Result<(), PackError> {
        let bad = |field| Err(PackError::BadHistory { field });
        let rises = |ids: &[ItemId]| ids.windows(2).all(|w| matches!(w, [a, b] if a < b));
        if !self.earlier.windows(2).all(|w| matches!(w, [a, b] if (a.version, a.content_hash) < (b.version, b.content_hash))) {
            return bad("earlier");
        }
        for e in &self.earlier {
            if !(1..version).contains(&e.version) {
                return bad("version");
            }
            if !rises(&e.same) || !rises(&e.in_place_of) || e.in_place_of.iter().any(|id| e.same.binary_search(id).is_ok()) {
                return bad("same");
            }
            if e.same.iter().chain(&e.in_place_of).any(|id| !has(id)) {
                return bad("symbols");
            }
        }
        Ok(())
    }

    fn of(&self, was: &PackKey) -> Option<&Earlier> {
        self.earlier.iter().find(|e| e.version == was.version && e.content_hash == was.content_hash)
    }

    /// Whether `item` is the same drawing in the content `was`.
    pub fn same_in(&self, was: &PackKey, item: &ItemId) -> bool {
        self.of(was).is_some_and(|e| e.same.binary_search(item).is_ok())
    }

    /// Whether `item` is meant to take the place of the one of its id in the content `was`.
    pub fn replaces_in(&self, was: &PackKey, item: &ItemId) -> bool {
        self.of(was).is_some_and(|e| e.in_place_of.binary_search(item).is_ok())
    }
}

/// Reads a file of format 3: one with a field of `not_yet` is refused by that field's name before the rest is looked at.
fn read_without<T: DeserializeOwned>(entry: &str, bytes: &[u8], max: u64, not_yet: &[&'static str]) -> Result<T, PackError> {
    let table: toml::Table = read_toml(entry, bytes, max)?;
    let not = |what: &str| PackError::NotYet { entry: shown(entry), what: what.to_owned() };
    if let Some(what) = not_yet.iter().find(|what| table.contains_key(**what)) {
        return Err(not(what));
    }
    let styles = table.get("styles").and_then(toml::Value::as_table);
    if styles.is_some_and(|styles| styles.values().any(|s| s.get("brush").is_some())) {
        return Err(not("brush"));
    }
    read_toml(entry, bytes, max)
}

/// Reads `pack.toml` of format 3.
pub(crate) fn read_manifest(bytes: &[u8], max: u64) -> Result<(Manifest, About), PackError> {
    read_without::<OutsideManifest>("pack.toml", bytes, max, NOT_IN_PACK)?.split()
}

fn max_styles<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<StyleKey, Style>, D::Error> {
    bounded_map(d, "styles", crate::look::MAX_STYLES)
}

/// `looks/<id>.toml` of format 3 as written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutsideLook {
    pub id: ItemId,
    #[serde(deserialize_with = "text")]
    pub name: String,
    pub mode: Mode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<ItemId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<ItemId>,
    /// One of our packs, which gives a new map in this look what this pack has no drawing for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filled_by: Option<PackId>,
    #[serde(default, deserialize_with = "max_styles")]
    pub styles: BTreeMap<StyleKey, Style>,
}

/// Reads a look of format 3, and which of our packs fills what it has not.
pub(crate) fn read_look(entry: &str, bytes: &[u8], max: u64) -> Result<(Look, Option<PackId>), PackError> {
    let OutsideLook { id, name, mode, palette, theme, filled_by, styles } = read_without(entry, bytes, max, NOT_IN_LOOK)?;
    if filled_by.as_ref().is_some_and(|by| by.as_str().contains('.')) {
        return Err(PackError::FilledBy { look: id.to_string() });
    }
    let look = Look { id, name, mode, theme, paper: None, palette, styles };
    look.validate()?;
    Ok((look, filled_by))
}

/// A font a text style names: by the hash of its file alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutsideFont {
    pub sha256: Sha256,
    #[serde(deserialize_with = "text")]
    pub family: String,
    pub version: ItemId,
}

fn max_fonts<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<OutsideFont>, D::Error> {
    bounded(d, "fonts", 16)
}

/// How a kind of name is lettered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutsideText {
    #[serde(deserialize_with = "max_fonts")]
    pub fonts: Vec<OutsideFont>,
    pub size: f64,
    pub case: TextCase,
    pub spacing: f64,
    #[serde(default)]
    pub weight: f64,
    pub fill: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halo: Option<Role>,
    pub halo_width: f64,
}

fn max_sets<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<SlotId, SymbolSet>, D::Error> {
    bounded_map(d, "slots", 256)
}
fn max_texts<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<ItemId, OutsideText>, D::Error> {
    bounded_map(d, "texts", 256)
}
fn max_classes<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<LabelClass, ItemId>, D::Error> {
    bounded_map(d, "label_classes", 256)
}
fn max_aliases<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<ItemId, ItemId>, D::Error> {
    bounded_map(d, "aliases", 256)
}

/// `themes/<id>.toml` of format 3 as written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutsideTheme {
    pub id: ItemId,
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "max_modes")]
    pub modes: Vec<Mode>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "max_classes")]
    pub label_classes: BTreeMap<LabelClass, ItemId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "max_aliases")]
    pub aliases: BTreeMap<ItemId, ItemId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "max_sets")]
    pub slots: BTreeMap<SlotId, SymbolSet>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "max_texts")]
    pub texts: BTreeMap<ItemId, OutsideText>,
}

/// Reads a theme of format 3.
pub(crate) fn read_theme(entry: &str, bytes: &[u8], max: u64) -> Result<Theme, PackError> {
    let raw: OutsideTheme = read_without(entry, bytes, max, NOT_IN_THEME)?;
    let font = |f: OutsideFont| FontRef { family: f.family, version: f.version, sha256: f.sha256.0 };
    let text = |t: OutsideText| TextStyle {
        fonts: t.fonts.into_iter().map(font).collect(),
        size: t.size,
        case: t.case,
        spacing: t.spacing,
        weight: t.weight,
        fill: t.fill,
        halo: t.halo,
        halo_width: t.halo_width,
    };
    let theme = Theme {
        id: raw.id,
        name: raw.name,
        modes: raw.modes,
        extends: None,
        slots: raw.slots,
        aliases: raw.aliases,
        lines: BTreeMap::new(),
        texts: raw.texts.into_iter().map(|(id, t)| (id, text(t))).collect(),
        line_classes: BTreeMap::new(),
        label_classes: raw.label_classes,
        ornaments: BTreeMap::new(),
        treatments: BTreeMap::new(),
        fills: BTreeMap::new(),
    };
    theme.validate()?;
    Ok(theme)
}

/// Reads `history.toml`; what it says of the pack's symbols is [`check`]'s.
pub(crate) fn read_history(bytes: &[u8], max: u64) -> Result<History, PackError> {
    read_toml(HISTORY_PATH, bytes, max)
}

/// `Ok` if `pack`, of format 3 and otherwise sound, is what such a pack may be: names a person can read, ids in parts, kinds of things this
/// program knows the first word of, paints and papers it draws, and a palette for every role its symbols use.
pub(crate) fn check(pack: &Pack, about: &About) -> Result<(), PackError> {
    let manifest = pack.manifest();
    for look in pack.looks() {
        parted(look.id.as_str())?;
        readable("look name", &look.name, 64)?;
    }
    for palette in pack.palettes() {
        parted(palette.id.as_str())?;
        readable("palette name", &palette.name, 64)?;
        let patterns = palette.roles.iter().filter_map(|(role, paint)| if let Paint::Pattern(p) = paint { Some((*role, p)) } else { None });
        for (role, pattern) in patterns.chain(palette.print.iter().filter_map(|(role, p)| p.pattern.as_ref().map(|p| (*role, p)))) {
            // Dots, of the palette's ink, in the shaded sides of a drawing: all that is drawn of patterns.
            if pattern.as_str() != "stipple" || role != Role::Shade || !matches!(palette.paint(Role::Ink), Some(Paint::Colour(_))) {
                return Err(PackError::PatternNotDrawn { palette: palette.id.to_string(), role: role.as_str(), pattern: pattern.to_string() });
            }
        }
    }
    for border in pack.borders() {
        parted(border.id.as_str())?;
        readable("border name", &border.name, 64)?;
    }
    for paper in pack.papers() {
        parted(paper.id.as_str())?;
        readable("paper name", &paper.name, 64)?;
        if paper.recipe_version != PAPER_RECIPE {
            return Err(PackError::PaperRecipe { paper: paper.id.to_string(), found: paper.recipe_version });
        }
    }
    for theme in pack.themes() {
        parted(theme.id.as_str())?;
        readable("theme name", &theme.name, 64)?;
        theme.texts.keys().chain(theme.aliases.keys()).try_for_each(|id| parted(id.as_str()))?;
        theme.slots.keys().try_for_each(|slot| check_slot(slot, &theme.modes))?;
        for font in theme.texts.values().flat_map(|t| &t.fonts) {
            parted(font.version.as_str())?;
            readable("font family", &font.family, 64)?;
        }
    }
    for symbol in pack.symbols() {
        parted(symbol.id().as_str())?;
        symbol.info().variant_group.as_ref().map_or(Ok(()), |group| parted(group.as_str()))?;
        check_slot(symbol.slot(), &[symbol.mode()])?;
        if symbol.parts().iter().any(|part| matches!(part.geometry, Geometry::Line(_))) {
            return Err(PackError::NotYet { entry: shown(&format!("symbols/{}.toml", symbol.id())), what: "line".into() });
        }
        let palette = pack.symbol_palette(symbol.mode()).ok_or(PackError::NoSymbolPalette { mode: symbol.mode() })?;
        if let Some(part) = symbol.parts().iter().find(|part| palette.paint(part.role).is_none()) {
            return Err(PackError::UnpaintedRole { palette: palette.id.to_string(), symbol: symbol.id().to_string(), role: part.role.as_str() });
        }
    }
    for (mode, id) in &about.symbol_palettes {
        if !manifest.modes.contains(mode) || pack.palette(id).is_none_or(|p| p.mode != *mode) {
            return Err(PackError::NoSymbolPalette { mode: *mode });
        }
    }
    if let Some(slot) = about.slot_names.keys().find(|slot| !pack.symbols().any(|s| s.slot() == *slot)) {
        return Err(PackError::UnknownReference { look: "pack.toml".into(), kind: "named slot", id: slot.to_string() });
    }
    about.history.check(manifest.version, |id| pack.symbol(id).is_some())
}
