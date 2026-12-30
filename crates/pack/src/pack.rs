//! A whole pack: its files read and checked together, its content hash, and exact resolution
//! (architecture §6.4, §6.5).
//!
//! A pack is a set of files, each a path and its bytes, handed in by the caller (`format` decodes
//! a folder or `.fmpack` bundle through `base::io`; this crate touches no file system):
//!
//! - `pack.toml`: the [`Manifest`];
//! - `themes/<id>.toml`: a [`crate::Theme`] with exact external dependency references;
//! - `looks/<id>.toml`: a [`Look`]; `palettes/<id>.toml`: a [`Palette`]; `papers/<id>.toml`: a
//!   [`PaperPreset`];
//! - `brushes/<id>.toml`: a brush [`Recipe`] (read and checked by `brush-model`: the term set, value
//!   ranges, the lattice pitch rule and `budget.max_cells` over the reference stroke);
//! - `symbols/<id>.toml`: a [`Symbol`], baked to grid geometry by the pack-build tool;
//! - `history.toml`: what is the same in earlier versions, of a pack made by others ([`crate::outside`], which says what else differs there);
//! - `ledger.toml`: the [`Ledger`], optional for now: when present it must list every other file
//!   with its SHA-256 (checked here); when absent the pack still loads, and [`Pack::require_ledger`]
//!   is what a caller that needs the record (installation, `cargo xtask assets`) asks.
//!
//! Any other path is refused. Every limit of [`PackLimits`] is checked before the work it bounds:
//! the file count and total bytes before any file is parsed, each file's bytes before it is.

use std::collections::BTreeMap;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_brush_model::Recipe;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::check::{int, len64};
use crate::ledger::LEDGER_PATH;
use crate::outside::{self, About, HISTORY_PATH};
use crate::{ItemId, Ledger, Look, Manifest, Mode, OUTSIDE_FORMAT, PACK_FORMAT, PackError, PackId, Palette, PaperPreset, SlotId, Symbol};

/// What one pack may hold, checked before the work each bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackLimits {
    /// Files in the pack. 1 to 65,536.
    pub max_files: u64,
    /// Bytes of all files together. 1 to 2³⁰.
    pub max_total_bytes: u64,
    /// Bytes of one TOML file other than a symbol. 1 to 2²⁰.
    pub max_toml_bytes: u64,
    /// Bytes of one symbol file. 1 to 2²⁴.
    pub max_symbol_bytes: u64,
    /// Bytes of `ledger.toml`, or of `history.toml`. 1 to 2²⁴.
    pub max_ledger_bytes: u64,
    /// Points of all symbols together. 1 to 2²⁶.
    pub max_points: u64,
}

impl Default for PackLimits {
    /// 1,024 files, 64 MiB in all, 64 KiB a TOML file, 2 MiB a symbol, 1 MiB the ledger (about
    /// 1 KiB an entry for the most files) and 2 million points (World Pencil, our richest, has 646,000).
    fn default() -> Self {
        Self {
            max_files: 1024,
            max_total_bytes: 64 << 20,
            max_toml_bytes: 64 << 10,
            max_symbol_bytes: 2 << 20,
            max_ledger_bytes: 1 << 20,
            max_points: 2_000_000,
        }
    }
}

impl PackLimits {
    /// The most bytes the file at `path` may have, by what kind of file a pack has there; `None` where a pack has none.
    pub fn of_file(&self, path: &str) -> Option<u64> {
        classify(path).map(|(kind, _)| match kind {
            Kind::Symbol => self.max_symbol_bytes,
            Kind::Ledger | Kind::History => self.max_ledger_bytes,
            _ => self.max_toml_bytes,
        })
    }

    pub fn validate(&self) -> Result<(), PackError> {
        int("pack.max_files", self.max_files, 1, 1 << 16)?;
        int("pack.max_total_bytes", self.max_total_bytes, 1, 1 << 30)?;
        int("pack.max_toml_bytes", self.max_toml_bytes, 1, 1 << 20)?;
        int("pack.max_symbol_bytes", self.max_symbol_bytes, 1, 1 << 24)?;
        int("pack.max_ledger_bytes", self.max_ledger_bytes, 1, 1 << 24)?;
        int("pack.max_points", self.max_points, 1, 1 << 26)
    }
}

/// The longest path shown in an error, in bytes.
const SHOWN_PATH: usize = 96;

/// `path` for an error message, cut to [`SHOWN_PATH`] bytes.
pub(crate) fn shown(path: &str) -> String {
    let mut end = path.len().min(SHOWN_PATH);
    while !path.is_char_boundary(end) {
        end -= 1;
    }
    path.get(..end).unwrap_or_default().to_owned()
}

pub(crate) fn read_toml<T: DeserializeOwned>(entry: &str, bytes: &[u8], max: u64) -> Result<T, PackError> {
    if len64(bytes.len()) > max {
        return Err(PackError::FileTooLarge { entry: shown(entry), max });
    }
    let text = std::str::from_utf8(bytes).map_err(|_| PackError::Parse { entry: shown(entry), detail: "the file is not UTF-8 text".into() })?;
    toml::from_str(text).map_err(|e| {
        let at = e.span().map_or(text.len(), |s| s.start.min(text.len()));
        let line = text.as_bytes()[..at].iter().filter(|&&b| b == b'\n').count() + 1;
        PackError::Parse { entry: shown(entry), detail: format!("line {line}: {}", e.message()) }
    })
}

/// A single file read on its own: `limits` are checked first (as [`Pack::load`] does), so no
/// caller can lift a ceiling, then the file's byte limit, before anything is parsed.
fn read_checked<T: DeserializeOwned>(entry: &str, bytes: &[u8], limits: &PackLimits, max: fn(&PackLimits) -> u64) -> Result<T, PackError> {
    limits.validate()?;
    read_toml(entry, bytes, max(limits))
}

/// Reads `pack.toml`, of any format this build knows; what one of format 3 says beyond a [`Manifest`] is with the pack ([`Pack::about`]).
pub fn read_manifest(bytes: &[u8], limits: &PackLimits) -> Result<Manifest, PackError> {
    limits.validate()?;
    manifest_of(bytes, limits.max_toml_bytes).map(|(manifest, _)| manifest)
}

/// [`read_manifest`], with what a pack made by others says of itself.
fn manifest_of(bytes: &[u8], max: u64) -> Result<(Manifest, Option<About>), PackError> {
    match outside::head(bytes, max)? {
        head if head.format > PACK_FORMAT => Err(PackError::Newer { name: head.name, needs: head.needs }),
        head if head.format == OUTSIDE_FORMAT => outside::read_manifest(bytes, max).map(|(manifest, about)| (manifest, Some(about))),
        _ => Ok((read_toml("pack.toml", bytes, max)?, None)),
    }
}

/// Reads a look file.
pub fn read_look(bytes: &[u8], limits: &PackLimits) -> Result<Look, PackError> {
    read_checked("look", bytes, limits, |l| l.max_toml_bytes)
}

/// Reads a palette file.
pub fn read_palette(bytes: &[u8], limits: &PackLimits) -> Result<Palette, PackError> {
    read_checked("palette", bytes, limits, |l| l.max_toml_bytes)
}

/// Reads a title border with its byte, piece and geometry limits.
pub fn read_border(bytes: &[u8], limits: &PackLimits) -> Result<crate::Border, PackError> {
    read_checked("border", bytes, limits, |l| l.max_toml_bytes)
}

/// Reads a paper preset file.
pub fn read_paper(bytes: &[u8], limits: &PackLimits) -> Result<PaperPreset, PackError> {
    read_checked("paper", bytes, limits, |l| l.max_toml_bytes)
}

/// Reads a brush recipe file into `brush-model`'s [`Recipe`], which checks it on the way in.
pub fn read_recipe(bytes: &[u8], limits: &PackLimits) -> Result<Recipe, PackError> {
    read_checked("brush", bytes, limits, |l| l.max_toml_bytes)
}

/// Reads a symbol file (baked grid geometry), checked as it is read.
pub fn read_symbol(bytes: &[u8], limits: &PackLimits) -> Result<Symbol, PackError> {
    limits.validate()?;
    read_symbol_at("symbol", bytes, limits.max_symbol_bytes)
}

// Keep validation outside serde so callers can inspect these rules without parsing text.
fn read_symbol_at(entry: &str, bytes: &[u8], max: u64) -> Result<Symbol, PackError> {
    let raw: crate::symbol::RawSymbol = read_toml(entry, bytes, max)?;
    Symbol::try_from(raw).map_err(|rule| match rule {
        PackError::AnchorOutsideFootprint | PackError::OutsideSymbol => PackError::Symbol { entry: shown(entry), rule: Box::new(rule) },
        _ => PackError::Parse { entry: shown(entry), detail: rule.to_string() },
    })
}

/// Reads `ledger.toml` on its own: its schema, order and no self-listing (checking it against the
/// files is [`Pack::load`]'s).
pub fn read_ledger(bytes: &[u8], limits: &PackLimits) -> Result<Ledger, PackError> {
    read_checked(LEDGER_PATH, bytes, limits, |l| l.max_ledger_bytes)
}

/// The kinds of file a pack holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Manifest,
    Theme,
    Look,
    Palette,
    Paper,
    Border,
    Brush,
    Symbol,
    Ledger,
    History,
}

/// The kind of file at `path`, and the id its name gives.
fn classify(path: &str) -> Option<(Kind, &str)> {
    if path == "pack.toml" {
        return Some((Kind::Manifest, ""));
    }
    if path == LEDGER_PATH {
        return Some((Kind::Ledger, ""));
    }
    if path == HISTORY_PATH {
        return Some((Kind::History, ""));
    }
    let (dir, file) = path.split_once('/')?;
    let (kind, ext) = match dir {
        "themes" => (Kind::Theme, ".toml"),
        "looks" => (Kind::Look, ".toml"),
        "palettes" => (Kind::Palette, ".toml"),
        "borders" => (Kind::Border, ".toml"),
        "papers" => (Kind::Paper, ".toml"),
        "brushes" => (Kind::Brush, ".toml"),
        "symbols" => (Kind::Symbol, ".toml"),
        _ => return None,
    };
    let id = file.strip_suffix(ext)?;
    ItemId::new(id).is_ok().then_some((kind, id))
}

/// A pack by identity and exact content, as a document records it (`doc::PackRef`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawPackKey")]
pub struct PackKey {
    pub id: PackId,
    pub version: u32,
    /// [`Pack::content_hash`].
    pub content_hash: [u8; 32],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPackKey {
    id: PackId,
    version: u32,
    content_hash: [u8; 32],
}
impl TryFrom<RawPackKey> for PackKey {
    type Error = PackError;
    fn try_from(k: RawPackKey) -> Result<Self, PackError> {
        let key = Self { id: k.id, version: k.version, content_hash: k.content_hash };
        key.validate()?;
        Ok(key)
    }
}
impl PackKey {
    pub fn validate(&self) -> Result<(), PackError> {
        int("pack key version", self.version.into(), 1, u32::MAX.into())
    }
}

/// How many bytes of lists, names and tree nodes a byte of a look, a palette, a record or any other text but a symbol's is counted as.
const TEXT_HELD: u64 = 2;

/// [`Pack::bytes`] of a pack with `symbols`, read from `files`.
fn held_bytes(symbols: &BTreeMap<ItemId, Symbol>, files: &[(&str, &[u8], Kind, &str)]) -> u64 {
    let entry = len64(size_of::<(ItemId, Symbol)>());
    let drawn =
        symbols.iter().fold(0u64, |n, (id, s)| n.saturating_add(entry).saturating_add(id.heap_bytes()).saturating_add(s.heap_bytes().unwrap_or(u64::MAX)));
    let text = files.iter().filter(|(_, _, kind, _)| *kind != Kind::Symbol).fold(0u64, |n, (_, bytes, _, _)| n.saturating_add(len64(bytes.len())));
    drawn.saturating_add(text.saturating_mul(TEXT_HELD))
}

/// Reads a theme schema, bounded before parsing.
pub fn read_theme(bytes: &[u8], limits: &PackLimits) -> Result<crate::Theme, PackError> {
    read_checked("theme", bytes, limits, |l| l.max_toml_bytes)
}

/// Counts for a package's card and command discovery. Borders are drawings of their own,
/// counted independently from placed symbols.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PackCounts {
    pub symbols: usize,
    pub looks: usize,
    pub papers: usize,
    pub borders: usize,
}

/// A pack, every file read and checked, and every reference between them resolved. Built only by
/// [`Pack::load`].
#[derive(Clone, Debug)]
pub struct Pack {
    manifest: Manifest,
    themes: BTreeMap<ItemId, crate::Theme>,
    content_hash: [u8; 32],
    looks: BTreeMap<ItemId, Look>,
    palettes: BTreeMap<ItemId, Palette>,
    papers: BTreeMap<ItemId, PaperPreset>,
    borders: BTreeMap<ItemId, crate::Border>,
    /// Each brush recipe, and a digest of its file's bytes (what [`crate::resolve_brush`]
    /// compares between packs).
    brushes: BTreeMap<String, (Recipe, [u8; 32])>,
    symbols: BTreeMap<ItemId, Symbol>,
    ledger: Option<Ledger>,
    /// Of a pack made by others.
    about: Option<About>,
    /// The person said that it may stand in for other versions of itself.
    stands_in: bool,
    /// See [`Pack::bytes`].
    bytes: u64,
}

impl Pack {
    /// Whether it is one of ours, which come with the program: their ids have no dot, and a pack made by others has its maker's
    /// name before one.
    pub fn is_ours(&self) -> bool {
        !self.manifest.id.as_str().contains('.')
    }

    /// Whether it may give what a map took from the version `version` of it, which is not here (docs/map-format.md §4.4): our
    /// packs do for their other versions, older or newer. Other content under the same version never does, and a pack made by others only
    /// where the person said so ([`Pack::standing_in`]).
    pub fn may_speak_for(&self, version: u32) -> bool {
        self.manifest.version != version && (self.is_ours() || self.stands_in)
    }

    /// The pack with the person's word on whether it, made by others, may stand in for other versions of itself. It is kept beside the pack
    /// and is no part of it: its content and its key stay.
    pub fn standing_in(self, yes: bool) -> Pack {
        Pack { stands_in: yes, ..self }
    }

    /// What anything made from the loaded packs goes by, to know them again: the content, and the word of [`Pack::standing_in`] where that is a yes.
    pub fn as_loaded(&self) -> [u8; 32] {
        if !self.stands_in || self.is_ours() {
            return self.content_hash;
        }
        let mut h = Hasher::new_derive_key(b"fantasymapcraft 2026-12 pack that stands in v1");
        h.update(&self.content_hash);
        h.finalize()
    }

    /// What a pack made by others says of itself beyond its manifest; none for ours.
    pub fn about(&self) -> Option<&About> {
        self.about.as_ref()
    }

    /// Whether `item` is the drawing that the content `was` of this pack had, by this pack's own record of its earlier versions.
    pub fn same_in(&self, was: &PackKey, item: &ItemId) -> bool {
        match &self.about {
            Some(about) => about.history.same_in(was, item),
            None => self.ledger.as_ref().is_some_and(|l| l.same_in(was, item)),
        }
    }

    /// Whether `item` was drawn anew to take the place of the one of its id in the content `was`, by the same record.
    pub fn replaces_in(&self, was: &PackKey, item: &ItemId) -> bool {
        match &self.about {
            Some(about) => about.history.replaces_in(was, item),
            None => self.ledger.as_ref().is_some_and(|l| l.replaces_in(was, item)),
        }
    }

    /// Reads a pack from its files (path, bytes) in any order (see the [module](self) docs).
    pub fn load(files: &[(&str, &[u8])], limits: &PackLimits) -> Result<Pack, PackError> {
        Pack::load_while(files, limits, &mut || true)
    }

    /// [`Pack::load`], which asks `go_on` before each file and ends as [`PackError::Stopped`] at the first no.
    pub fn load_while(files: &[(&str, &[u8])], limits: &PackLimits, go_on: &mut dyn FnMut() -> bool) -> Result<Pack, PackError> {
        limits.validate()?;
        if len64(files.len()) > limits.max_files {
            return Err(PackError::PackTooLarge { what: "files", max: limits.max_files });
        }
        let mut total = 0u64;
        for (_, bytes) in files {
            total = total
                .checked_add(len64(bytes.len()))
                .filter(|&t| t <= limits.max_total_bytes)
                .ok_or(PackError::PackTooLarge { what: "bytes in all", max: limits.max_total_bytes })?;
        }
        // What it is, before anything is refused that a later format may have.
        let (_, toml) = files.iter().find(|(path, _)| *path == "pack.toml").ok_or(PackError::NoManifest)?;
        let (manifest, mut about) = manifest_of(toml, limits.max_toml_bytes)?;
        let mut sorted = Vec::with_capacity(files.len());
        for &(path, bytes) in files {
            let (kind, id) = classify(path).ok_or_else(|| PackError::UnknownEntry { entry: shown(path) })?;
            match kind {
                Kind::Brush | Kind::Ledger if about.is_some() => {
                    return Err(PackError::NotYet { entry: shown(path), what: path.split('/').next().unwrap_or(path).to_owned() });
                }
                Kind::History if about.is_none() => return Err(PackError::UnknownEntry { entry: shown(path) }),
                _ => {}
            }
            sorted.push((path, bytes, kind, id));
        }
        sorted.sort_unstable_by(|a, b| a.0.cmp(b.0));
        if let Some(pair) = sorted.windows(2).find(|w| matches!(w, [a, b] if a.0 == b.0)) {
            return Err(PackError::DuplicateEntry { entry: pair.first().map(|e| shown(e.0)).unwrap_or_default() });
        }
        let content_hash = content_hash(sorted.iter().map(|&(path, bytes, _, _)| (path, bytes)));

        let mut borders = BTreeMap::new();
        let mut ledger = None;
        let mut points = 0u64;
        let mut themes = BTreeMap::new();
        let (mut looks, mut palettes, mut papers, mut brushes, mut symbols) =
            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        for &(path, bytes, kind, id) in &sorted {
            if !go_on() {
                return Err(PackError::Stopped);
            }
            let mismatch = || PackError::NameMismatch { entry: shown(path) };
            match kind {
                Kind::Theme => {
                    let theme: crate::Theme =
                        if about.is_some() { outside::read_theme(path, bytes, limits.max_toml_bytes)? } else { read_toml(path, bytes, limits.max_toml_bytes)? };
                    if theme.id.as_str() != id {
                        return Err(mismatch());
                    }
                    themes.insert(theme.id.clone(), theme);
                }
                Kind::Manifest => {}
                Kind::History => {
                    if let Some(about) = &mut about {
                        about.history = outside::read_history(bytes, limits.max_ledger_bytes)?;
                    }
                }
                Kind::Ledger => ledger = Some(read_toml::<Ledger>(path, bytes, limits.max_ledger_bytes)?),
                Kind::Look => {
                    let (look, filled_by): (Look, _) = if about.is_some() {
                        outside::read_look(path, bytes, limits.max_toml_bytes)?
                    } else {
                        (read_toml(path, bytes, limits.max_toml_bytes)?, None)
                    };
                    if look.id.as_str() != id {
                        return Err(mismatch());
                    }
                    if let (Some(about), Some(by)) = (&mut about, filled_by) {
                        about.filled_by.insert(look.id.clone(), by);
                    }
                    looks.insert(look.id.clone(), look);
                }
                Kind::Palette => {
                    let palette: Palette = read_toml(path, bytes, limits.max_toml_bytes)?;
                    if palette.id.as_str() != id {
                        return Err(mismatch());
                    }
                    palettes.insert(palette.id.clone(), palette);
                }
                Kind::Border => {
                    if manifest.format < 3 {
                        return Err(PackError::NeedsFormat { look: id.to_owned(), feature: "borders", found: manifest.format, needed: 3 });
                    }
                    let border: crate::Border = read_toml(path, bytes, limits.max_toml_bytes)?;
                    if border.id.as_str() != id {
                        return Err(mismatch());
                    }
                    points = points.saturating_add(border.points());
                    if points > limits.max_points {
                        return Err(PackError::PackTooLarge { what: "points in its drawings", max: limits.max_points });
                    }
                    borders.insert(border.id.clone(), border);
                }
                Kind::Paper => {
                    let paper: PaperPreset = read_toml(path, bytes, limits.max_toml_bytes)?;
                    if paper.id.as_str() != id {
                        return Err(mismatch());
                    }
                    papers.insert(paper.id.clone(), paper);
                }
                Kind::Brush => {
                    let recipe: Recipe = read_toml(path, bytes, limits.max_toml_bytes)?;
                    if recipe.id.as_str() != id {
                        return Err(mismatch());
                    }
                    brushes.insert(id.to_owned(), (recipe, brush_digest(bytes)));
                }
                Kind::Symbol => {
                    let symbol = read_symbol_at(path, bytes, limits.max_symbol_bytes)?;
                    if symbol.id().as_str() != id {
                        return Err(mismatch());
                    }
                    points = points.saturating_add(symbol.points());
                    if points > limits.max_points {
                        return Err(PackError::PackTooLarge { what: "points in its symbols", max: limits.max_points });
                    }
                    symbols.insert(symbol.id().clone(), symbol);
                }
            }
        }
        for symbol in symbols.values_mut() {
            if let Some(percent) = manifest.sizes.get(symbol.slot()) {
                symbol.resize(*percent);
            }
        }
        if let Some(ledger) = &ledger {
            let files: Vec<(&str, &[u8])> = sorted.iter().map(|&(path, bytes, _, _)| (path, bytes)).collect();
            ledger.check_files(&files)?;
            if ledger.earlier.iter().any(|e| e.version.get() >= manifest.version) {
                return Err(PackError::BadLedger { field: "earlier" });
            }
        }
        let bytes = borders.iter().fold(held_bytes(&symbols, &sorted), |n, (id, border)| {
            n.saturating_add(size_of::<(ItemId, crate::Border)>() as u64).saturating_add(id.heap_bytes()).saturating_add(border.heap_bytes())
        });
        let pack = Pack { manifest, themes, content_hash, looks, palettes, papers, borders, brushes, symbols, ledger, about, stands_in: false, bytes };
        if let Some(about) = &pack.about {
            outside::check(&pack, about)?;
        }
        pack.check_references()?;
        Ok(pack)
    }

    /// Every look, palette and symbol is for a mode the pack declares, and every look names only
    /// papers, brushes and palettes (of its own mode) the pack has.
    fn check_references(&self) -> Result<(), PackError> {
        let declared = |kind, id: &ItemId, mode: Mode| {
            if self.manifest.modes.contains(&mode) { Ok(()) } else { Err(PackError::ModeNotInPack { kind, id: id.to_string() }) }
        };
        for slot in &self.manifest.area_slots {
            if !self.symbols.values().any(|symbol| symbol.slot() == slot) {
                return Err(PackError::UnknownReference { look: "pack.toml".into(), kind: "area slot", id: slot.to_string() });
            }
        }
        for (kept, instead) in &self.manifest.kept_slots {
            let modes = |slot: &SlotId| self.symbols.values().filter(|s| s.slot() == slot).map(|s| s.mode()).collect::<std::collections::BTreeSet<_>>();
            let (had, has) = (modes(kept), modes(instead));
            if had.is_empty() {
                return Err(PackError::UnknownReference { look: "pack.toml".into(), kind: "kept slot", id: kept.to_string() });
            }
            // What is taken instead is there on every kind of map the kept one is on.
            if let Some(mode) = had.difference(&has).next() {
                return Err(PackError::KeptWithoutInstead { slot: kept.to_string(), instead: instead.to_string(), mode: *mode });
            }
        }
        for slot in self.manifest.sizes.keys() {
            if !self.symbols.values().any(|symbol| symbol.slot() == slot) {
                return Err(PackError::UnknownReference { look: "pack.toml".into(), kind: "sized slot", id: slot.to_string() });
            }
        }
        for look in self.looks.values() {
            let unknown = |kind, id: &str| PackError::UnknownReference { look: look.id.to_string(), kind, id: id.to_owned() };
            if !self.manifest.modes.contains(&look.mode) {
                return Err(PackError::ModeNotDeclared { look: look.id.to_string() });
            }
            if let Some(id) = &look.theme {
                let theme = self.themes.get(id).ok_or_else(|| PackError::UnknownReference { look: look.id.to_string(), kind: "theme", id: id.to_string() })?;
                if !theme.modes.contains(&look.mode) {
                    return Err(PackError::BadTheme { field: "look theme mode" });
                }
            }
            if let Some(paper) = &look.paper
                && !self.papers.contains_key(paper)
            {
                return Err(unknown("paper preset", paper.as_str()));
            }
            if let Some(id) = &look.palette {
                let palette = self.palettes.get(id).ok_or_else(|| unknown("palette", id.as_str()))?;
                if palette.mode != look.mode {
                    return Err(PackError::PaletteOfAnotherMode { look: look.id.to_string() });
                }
            }
            if self.manifest.format < 2 && look.styles.values().any(|s| s.coast.is_some()) {
                return Err(PackError::NeedsFormat { look: look.id.to_string(), feature: "coast", found: self.manifest.format, needed: 2 });
            }
            for brush in look.styles.values().filter_map(|s| s.brush.as_ref()) {
                if !self.brushes.contains_key(brush.as_str()) {
                    return Err(unknown("brush", brush.as_str()));
                }
            }
        }
        for theme in self.themes.values() {
            theme.check_pack(self)?;
        }
        for palette in self.palettes.values() {
            declared("palette", &palette.id, palette.mode)?;
        }
        for symbol in self.symbols.values() {
            declared("symbol", symbol.id(), symbol.mode())?;
        }
        Ok(())
    }

    pub fn theme(&self, id: &ItemId) -> Option<&crate::Theme> {
        self.themes.get(id)
    }
    pub fn themes(&self) -> impl Iterator<Item = &crate::Theme> {
        self.themes.values()
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The pack's ledger, if it has one (checked against its files by [`Pack::load`]).
    pub fn ledger(&self) -> Option<&Ledger> {
        self.ledger.as_ref()
    }

    /// The pack's ledger, or [`PackError::NoLedger`]: for callers that accept only packs that
    /// carry their record (installation, `cargo xtask assets`; N-S-18, N-S-19).
    pub fn require_ledger(&self) -> Result<&Ledger, PackError> {
        self.ledger.as_ref().ok_or(PackError::NoLedger)
    }

    /// BLAKE3 over every file's path and bytes, in path order: the pack's exact content.
    pub fn content_hash(&self) -> [u8; 32] {
        self.content_hash
    }

    /// What it holds in memory, in bytes: its symbols by what their lists take, all else at [`TEXT_HELD`] times the text it was
    /// read from, which is an estimate.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// What a document records to name this exact pack.
    pub fn key(&self) -> PackKey {
        PackKey { id: self.manifest.id.clone(), version: self.manifest.version, content_hash: self.content_hash }
    }

    pub fn looks(&self) -> impl Iterator<Item = &Look> {
        self.looks.values()
    }

    pub fn look(&self, id: &ItemId) -> Option<&Look> {
        self.looks.get(id)
    }

    pub fn palette(&self, id: &ItemId) -> Option<&Palette> {
        self.palettes.get(id)
    }

    pub fn palettes(&self) -> impl Iterator<Item = &Palette> {
        self.palettes.values()
    }

    /// The palette `look` paints its roles with, if it names one (the pack checked that it has it).
    pub fn look_palette(&self, look: &Look) -> Option<&Palette> {
        look.palette.as_ref().and_then(|id| self.palettes.get(id))
    }

    /// A package's resizable title border.
    pub fn border(&self, id: &ItemId) -> Option<&crate::Border> {
        self.borders.get(id)
    }

    pub fn counts(&self) -> PackCounts {
        PackCounts { symbols: self.symbols.len(), looks: self.looks.len(), papers: self.papers.len(), borders: self.borders.len() }
    }

    pub fn borders(&self) -> impl Iterator<Item = &crate::Border> {
        self.borders.values()
    }

    pub fn paper(&self, id: &ItemId) -> Option<&PaperPreset> {
        self.papers.get(id)
    }

    pub fn papers(&self) -> impl Iterator<Item = &PaperPreset> {
        self.papers.values()
    }

    /// The recipe this pack holds as `id`, at whatever version it has. What a stroke's brush
    /// draws with is [`crate::resolve_brush`]'s to say, across the packs loaded.
    pub fn brush(&self, id: &str) -> Option<&Recipe> {
        self.brushes.get(id).map(|(r, _)| r)
    }

    /// The recipe this pack holds as `id`, and the digest of its file's bytes.
    pub(crate) fn brush_entry(&self, id: &str) -> Option<(&Recipe, &[u8; 32])> {
        self.brushes.get(id).map(|(r, d)| (r, d))
    }

    pub fn brushes(&self) -> impl Iterator<Item = &Recipe> {
        self.brushes.values().map(|(r, _)| r)
    }

    /// The palette that paints this pack's symbols of `mode` in the roles a map's look does not: the one a pack made by others names
    /// for it; of ours the first of that mode, by id.
    pub fn symbol_palette(&self, mode: Mode) -> Option<&Palette> {
        match &self.about {
            Some(about) => about.symbol_palettes.get(&mode).and_then(|id| self.palettes.get(id)),
            None => self.palettes.values().find(|p| p.mode == mode),
        }
    }

    /// Whether `item` is the same drawing here and in `other`: the same symbol, placed as large, its
    /// roles painted alike by each pack's own palette ([`Pack::symbol_palette`]). A symbol both lack
    /// is not one.
    pub fn same_drawing(&self, other: &Pack, item: &ItemId) -> bool {
        let (Some(a), Some(b)) = (self.symbol(item), other.symbol(item)) else { return false };
        let (ours, theirs) = (self.symbol_palette(a.mode()), other.symbol_palette(b.mode()));
        let painted = |p: Option<&Palette>, role| p.map(|p| (p.paint(role).cloned(), p.print(role).cloned())).unwrap_or_default();
        let alike = |role| painted(ours, role) == painted(theirs, role);
        // A pattern is drawn in its palette's ink.
        let in_ink = |role| matches!(painted(ours, role).0, Some(crate::Paint::Pattern(_)));
        a == b && a.parts().iter().all(|p| alike(p.role) && (!in_ink(p.role) || alike(crate::Role::Ink)))
    }

    pub fn symbol(&self, id: &ItemId) -> Option<&Symbol> {
        self.symbols.get(id)
    }

    /// The slot to take instead of `slot`, where this pack keeps that one only for maps that have it ([`Manifest::kept_slots`]): it
    /// has symbols for every mode `slot` has. It says nothing of another pack's symbols of `slot`.
    pub fn instead_of(&self, slot: &str) -> Option<&SlotId> {
        self.manifest.kept_slots.iter().find(|(kept, _)| kept.as_str() == slot).map(|(_, instead)| instead)
    }

    /// Whether this pack explicitly declares the slot suitable for filling an area; one it keeps for maps that have it is as the
    /// slot taken instead.
    pub fn is_area_slot(&self, slot: &str) -> bool {
        let slot = self.instead_of(slot).map_or(slot, SlotId::as_str);
        self.manifest.area_slots.iter().any(|s| s.as_str() == slot)
    }

    /// Whether `symbol` may fill an area: the slot it is filed under is an area slot, or one a theme of this pack gives it to
    /// is, for what is offered under a kind fills what that kind does.
    pub fn may_fill_areas(&self, symbol: &Symbol) -> bool {
        self.is_area_slot(symbol.slot().as_str())
            || self.themes().flat_map(|t| &t.slots).any(|(slot, set)| self.is_area_slot(slot.as_str()) && set.variants.contains(symbol.id()))
    }

    pub fn symbols(&self) -> impl Iterator<Item = &Symbol> {
        self.symbols.values()
    }

    /// The theme of `look`, when this pack holds that look.
    pub fn look_theme(&self, look: &Look) -> Option<&crate::Theme> {
        self.look(&look.id).filter(|own| *own == look).and_then(|own| own.theme.as_ref()).and_then(|t| self.theme(t))
    }

    /// The symbols of `mode` that fill `slot` in this pack, in id order: those `theme` (the look's,
    /// [`Pack::look_theme`]) names for it, which may be filed under another slot; else, as for a map in another pack's look, those
    /// filed under it and those any theme of this pack gives it.
    pub fn fills(&self, slot: &SlotId, mode: Mode, theme: Option<&crate::Theme>) -> Vec<&Symbol> {
        match theme.and_then(|t| t.slots.get(slot)) {
            Some(set) => {
                let ids: std::collections::BTreeSet<&ItemId> = set.variants.iter().collect();
                ids.into_iter().filter_map(|id| self.symbol(id)).filter(|s| s.mode() == mode).collect()
            }
            None => self.symbols().filter(|s| s.mode() == mode && self.may_fill(s, slot)).collect(),
        }
    }

    /// Whether `symbol` may stand in `slot`: it is filed under it, or a theme of this pack names it
    /// for that slot.
    pub fn may_fill(&self, symbol: &Symbol, slot: &SlotId) -> bool {
        symbol.slot() == slot || self.themes().any(|t| t.slots.get(slot).is_some_and(|set| set.variants.contains(symbol.id())))
    }

    /// Whether `slot` is only this pack's own name for symbols its themes give to slots of another
    /// name: every symbol of `mode` filed under it is so given. A chooser offers those by the other
    /// slots, not twice.
    pub fn only_lent(&self, slot: &SlotId, mode: Mode) -> bool {
        let lent = |s: &Symbol| self.themes().any(|t| t.slots.iter().any(|(to, set)| to != slot && set.variants.contains(s.id())));
        let mut filed = self.symbols().filter(|s| s.slot() == slot && s.mode() == mode).peekable();
        filed.peek().is_some() && filed.all(lent)
    }

    /// The slot `symbol` stands in on a map: the one it is filed under, or where that is only this
    /// pack's own name ([`Pack::only_lent`]), the first its themes give it to, in byte order.
    pub fn map_slot<'a>(&'a self, symbol: &'a Symbol) -> &'a SlotId {
        let own = symbol.slot();
        if !self.only_lent(own, symbol.mode()) {
            return own;
        }
        let given = self.themes().flat_map(|t| &t.slots).filter(|(slot, set)| *slot != own && set.variants.contains(symbol.id())).map(|(slot, _)| slot);
        given.min().unwrap_or(own)
    }
}

/// BLAKE3 of a brush file's bytes, as read: two packs' recipes are the same when these are.
fn brush_digest(bytes: &[u8]) -> [u8; 32] {
    let mut h = Hasher::new_derive_key(b"fantasymapcraft 2026-12 brush file v1");
    h.update(bytes);
    h.finalize()
}

/// The content hash of files given in path order: BLAKE3 in key-derivation mode, over each path
/// and its bytes, each preceded by its length (little-endian `u64`), so no two different sets of
/// files hash alike by moving bytes between paths.
fn content_hash<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> [u8; 32] {
    let mut h = Hasher::new_derive_key(b"fantasymapcraft 2026-11 pack content v1");
    for (path, bytes) in files {
        h.update(&len64(path.len()).to_le_bytes()).update(path.as_bytes());
        h.update(&len64(bytes.len()).to_le_bytes()).update(bytes);
    }
    h.finalize()
}

/// The pack `want` names, exactly (id, version and content hash), from those `available`
/// (embedded, installed or built in; architecture §6.4). Nothing else is substituted: when it is
/// not there, [`PackError::Missing`] lists the versions of the same pack that are, for the
/// engine to offer as a preview and an explicit substitution. One symbol of it may still be found
/// in a newer version that records it is the same drawing, or declares one in its place: [`crate::resolve_item`].
pub fn resolve<'a>(want: &PackKey, available: impl IntoIterator<Item = &'a Pack>) -> Result<&'a Pack, PackError> {
    let mut others = Vec::new();
    for pack in available {
        if pack.manifest.id != want.id {
            continue;
        }
        if pack.manifest.version == want.version && pack.content_hash == want.content_hash {
            return Ok(pack);
        }
        others.push(pack.manifest.version);
    }
    others.sort_unstable();
    others.dedup();
    Err(PackError::Missing { id: want.id.to_string(), version: want.version, others })
}
