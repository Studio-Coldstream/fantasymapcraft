//! A pack's provenance record, `ledger.toml` (R4 plan §3.3; N-S-18, N-S-19).
//!
//! One entry per file of the pack except the ledger itself (whose bytes are in the pack's content
//! hash), sorted by path, each unique. Every entry records the file's SHA-256, its licence
//! ([`LEDGER_LICENCES`]: CC0-1.0 for pack art, D46), its authors, its [`AssetKind`], its revision
//! and, except for a preview, the [`Receipt`] that approved it; and the fields its kind requires,
//! and no others:
//!
//! | `kind` | Fields |
//! |---|---|
//! | `generated` | `generator = { id, version, seed }`, `params_sha256` |
//! | `authored` | `method` (one line) |
//! | `derived` | `transform = { id, version }`, `inputs = [{ path, pack or pipeline, sha256 }]` |
//! | `preview` | `render = { algorithm, size, specimen_sha256, look, inputs_sha256 }`; no receipt |
//!
//! This module checks one ledger on its own (schema, order, no self-listing); [`crate::Pack::load`]
//! checks it against the pack's files (every file listed, no entry without its file, each hash
//! the file's, each local input another file of the pack with that hash). A pipeline input (a
//! repository file under [`PIPELINE_ROOT`], such as a parameter snapshot) is held here only to
//! its form: whether it exists with its hash is the pipeline's rebuild. Nothing is rebuilt
//! here, and receipts are only named: issuing and checking them against the approvals is the pack
//! pipeline's (`packtool`, `cargo xtask assets`).
//!
//! **Earlier versions** (#992). `[[earlier]]` lists the pack's earlier contents, each by its version
//! and content hash, and a symbol's `since` is the least of those versions that had this same drawing
//! ([`crate::Pack::same_drawing`]). A content of that version or a later one that did not have it all
//! the same, one from a branch's work in progress say, names the symbol in its `other`. So the record
//! is exact for each content ([`Ledger::same_in`]), and a map that names an exact drawing of an earlier
//! version finds it here when it is unchanged ([`crate::resolve_item`]), and only then. `packtool`
//! derives it from the repository's history.
//!
//! **Replacements.** A symbol drawn anew may be declared to take the place of the earlier one of its id: its `replaces` is the
//! least of those versions whose drawing it stands in for, and a content of that version or a later one of which that is not so
//! names it in its `apart` ([`Ledger::replaces_in`]). It is never worked out from the drawings: without the declaration a changed
//! symbol stands in for nothing. `packtool` takes it from `pipelines/redrawn/` and checks it against the history.
//!
//! An input names its kind by its key (`path`, `pack`, `pipeline`), and unknown keys are refused:
//! a reader that predates a kind refuses the ledger, naming the key it does not know, rather than
//! reading the input as another kind.

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};

use jiff::civil::Date;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::check::{bounded, bounded_str, bounded_text, count, len64, name, stored_struct};
use crate::{ItemId, PackError, PackKey, Sha256};

/// The ledger's own path in a pack.
pub const LEDGER_PATH: &str = "ledger.toml";

/// The licences a ledger entry may record: pack art is CC0-1.0 (D46). Fonts, the other licences of
/// AGENTS.md's list, are never pack files (they live in craft-fonts and are referenced by
/// identity; rule 25).
pub const LEDGER_LICENCES: &[&str] = &["CC0-1.0"];

/// The most entries a ledger may have (the ceiling of [`crate::PackLimits::max_files`]).
pub const MAX_LEDGER_ENTRIES: u64 = 1 << 16;

/// The longest path an entry may name, in bytes.
pub const MAX_LEDGER_PATH: u64 = 128;

/// The most authors of one entry.
pub const MAX_AUTHORS: u64 = 16;

/// The longest `method`, in characters.
pub const MAX_METHOD_CHARS: u64 = 200;

/// The most inputs of one derived entry.
pub const MAX_INPUTS: u64 = 64;

/// The most earlier versions a ledger lists.
pub const MAX_EARLIER: u64 = 1024;

/// The folder a pack's symbols are in, with its trailing `/`: the only files with a
/// [`LedgerEntry::since`].
pub const SYMBOLS_ROOT: &str = "symbols/";

/// The folder of the repository a pipeline input lies in, with its trailing `/`.
pub const PIPELINE_ROOT: &str = "pipelines/";

/// The largest side of a preview, in pixels.
pub const MAX_PREVIEW_SIDE: u32 = 16_384;

/// A calendar date, written `YYYY-MM-DD` and nothing else (D35: checked with `jiff`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate(Date);

impl CalendarDate {
    /// Reads a date written `YYYY-MM-DD`: a real calendar day, in that one spelling.
    pub fn parse(s: &str) -> Result<CalendarDate, PackError> {
        let date: Date = s.parse().map_err(|_| PackError::BadDate)?;
        // jiff also reads other ISO 8601 spellings (a time, a sign, the basic format); one date
        // has one text here.
        if date.to_string() != s || s.len() != 10 {
            return Err(PackError::BadDate);
        }
        Ok(CalendarDate(date))
    }

    pub fn date(&self) -> Date {
        self.0
    }
}

impl fmt::Display for CalendarDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Serialize for CalendarDate {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CalendarDate {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        CalendarDate::parse(&bounded_text(d, "date", 32)?).map_err(serde::de::Error::custom)
    }
}

/// How a file of a pack was made (R4 plan §3.3; origin rule D77: no other kind exists).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    /// Drawn by a pack-tool generator from a seed and a parameter snapshot.
    Generated,
    /// Written by a person (palettes, looks, themes, `pack.toml`).
    Authored,
    /// Made by a pack-tool transform of other files.
    Derived,
    /// Rendered from the specimen map; approved by its rebuild, so it has no receipt.
    Preview,
}

impl AssetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AssetKind::Generated => "generated",
            AssetKind::Authored => "authored",
            AssetKind::Derived => "derived",
            AssetKind::Preview => "preview",
        }
    }
}

/// The approval receipt an entry names (R4 plan §3.4): its id in the pack's append-only approvals
/// and the day it was given. Whether it exists and binds this entry is the pipeline's check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub id: NonZeroU64,
    pub on: CalendarDate,
}

/// The generator that drew a `generated` file, by id and version, and its seed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratorRef {
    pub id: ItemId,
    pub version: NonZeroU32,
    pub seed: u64,
}

/// The transform that made a `derived` file, by id and version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransformRef {
    pub id: ItemId,
    pub version: NonZeroU32,
}

bounded_str!(max_path, "ledger path", MAX_LEDGER_PATH);

fn max_path_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    max_path(d).map(Some)
}

stored_struct! {
    /// One input of a `derived` file: another file of this pack (`path`), another exact pack
    /// (`pack`) or a file of the pack pipeline (`pipeline`: a plain repository path under
    /// [`PIPELINE_ROOT`]), exactly one of the three, with the SHA-256 of what was read.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct DerivedInput via RawDerivedInput = "RawDerivedInput", checked |i| i.validate();
    {
        #[serde(default, deserialize_with = "max_path_opt", skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pack: Option<PackKey>,
        #[serde(default, deserialize_with = "max_path_opt", skip_serializing_if = "Option::is_none")]
        pub pipeline: Option<String>,
        pub sha256: Sha256,
    }
}

impl DerivedInput {
    pub fn validate(&self) -> Result<(), PackError> {
        if let Some(key) = &self.pack {
            key.validate()?;
        }
        match (&self.path, &self.pack, &self.pipeline) {
            (Some(path), None, None) if !path.is_empty() => Ok(()),
            (None, Some(_), None) => Ok(()),
            (None, None, Some(pipeline)) if pipeline_path(pipeline) => Ok(()),
            (None, None, Some(_)) => Err(PackError::BadLedger { field: "inputs.pipeline" }),
            _ => Err(PackError::BadLedger { field: "inputs" }),
        }
    }
}

/// Whether `path` is a pipeline input's form: at most [`MAX_LEDGER_PATH`] bytes, under
/// [`PIPELINE_ROOT`] and below it, each `/`-separated component a plain name (not empty, `.` or
/// `..`, without `\`, `:` or a control character).
fn pipeline_path(path: &str) -> bool {
    len64(path.len()) <= MAX_LEDGER_PATH
        && path.strip_prefix(PIPELINE_ROOT).is_some_and(|rest| {
            rest.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && !c.chars().any(|ch| ch == '\\' || ch == ':' || ch.is_control()))
        })
}

stored_struct! {
    /// How a preview was rendered (checked by rendering it again, on Linux).
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct RenderRecord via RawRenderRecord = "RawRenderRecord", checked |r| r.validate();
    {
        /// The renderer, by id.
        pub algorithm: ItemId,
        /// Width and height in pixels, each 1 to [`MAX_PREVIEW_SIDE`].
        pub size: [u32; 2],
        pub specimen_sha256: Sha256,
        /// The look it shows.
        pub look: ItemId,
        pub inputs_sha256: Sha256,
    }
}

impl RenderRecord {
    pub fn validate(&self) -> Result<(), PackError> {
        for side in self.size {
            crate::check::int("render.size", side.into(), 1, MAX_PREVIEW_SIDE.into())?;
        }
        Ok(())
    }
}

bounded_str!(max_licence, "licence", crate::manifest::MAX_LICENCE);
bounded_str!(max_method, "method", 4 * MAX_METHOD_CHARS);

fn max_method_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    max_method(d).map(Some)
}

fn max_authors<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    struct Author(String);
    impl<'de> Deserialize<'de> for Author {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            bounded_text(d, "author", 256).map(Author)
        }
    }
    Ok(bounded::<D, Author>(d, "authors", MAX_AUTHORS)?.into_iter().map(|a| a.0).collect())
}

fn max_inputs<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<DerivedInput>>, D::Error> {
    bounded(d, "inputs", MAX_INPUTS).map(Some)
}

stored_struct! {
    /// One file's record (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct LedgerEntry via RawLedgerEntry = "RawLedgerEntry", checked |e| e.validate();
    {
        /// The file's path in the pack.
        #[serde(deserialize_with = "max_path")]
        pub path: String,
        /// SHA-256 of the file's bytes.
        pub sha256: Sha256,
        /// One of [`LEDGER_LICENCES`].
        #[serde(deserialize_with = "max_licence")]
        pub licence: String,
        /// 1 to [`MAX_AUTHORS`] names, each 1 to 64 characters.
        #[serde(deserialize_with = "max_authors")]
        pub authors: Vec<String>,
        pub kind: AssetKind,
        /// The file's revision: 1, 2, 3 … (its receipts' progression is the pipeline's check).
        pub revision: NonZeroU32,
        /// Symbols only: the least version of [`Ledger::earlier`] that has this same drawing. None: none
        /// listed has it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub since: Option<NonZeroU32>,
        /// Symbols only: the least version of [`Ledger::earlier`] whose drawing of this id this one takes the place of. None: it
        /// takes no drawing's place.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub replaces: Option<NonZeroU32>,
        /// The approval; every kind but `preview` has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub receipt: Option<Receipt>,
        /// `generated` only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generator: Option<GeneratorRef>,
        /// `generated` only: the parameter snapshot's SHA-256.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub params_sha256: Option<Sha256>,
        /// `authored` only: how, in one line of 1 to [`MAX_METHOD_CHARS`] characters.
        #[serde(default, deserialize_with = "max_method_opt", skip_serializing_if = "Option::is_none")]
        pub method: Option<String>,
        /// `derived` only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub transform: Option<TransformRef>,
        /// `derived` only: 1 to [`MAX_INPUTS`] inputs.
        #[serde(default, deserialize_with = "max_inputs", skip_serializing_if = "Option::is_none")]
        pub inputs: Option<Vec<DerivedInput>>,
        /// `preview` only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub render: Option<RenderRecord>,
    }
}

impl LedgerEntry {
    pub fn validate(&self) -> Result<(), PackError> {
        if self.path.is_empty() || len64(self.path.len()) > MAX_LEDGER_PATH {
            return Err(PackError::BadLedger { field: "path" });
        }
        if !LEDGER_LICENCES.contains(&self.licence.as_str()) {
            return Err(PackError::LedgerLicence { entry: self.path.clone() });
        }
        count("authors", self.authors.len(), 1, MAX_AUTHORS)?;
        for author in &self.authors {
            name("author", author)?;
        }
        if self.since.is_some() && !self.path.starts_with(SYMBOLS_ROOT) {
            return Err(PackError::BadLedger { field: "since" });
        }
        if self.replaces.is_some() && !self.path.starts_with(SYMBOLS_ROOT) {
            return Err(PackError::BadLedger { field: "replaces" });
        }
        let kind = self.kind;
        let has = [
            ("receipt", self.receipt.is_some()),
            ("generator", self.generator.is_some()),
            ("params_sha256", self.params_sha256.is_some()),
            ("method", self.method.is_some()),
            ("transform", self.transform.is_some()),
            ("inputs", self.inputs.is_some()),
            ("render", self.render.is_some()),
        ];
        let wants: &[&str] = match kind {
            AssetKind::Generated => &["receipt", "generator", "params_sha256"],
            AssetKind::Authored => &["receipt", "method"],
            AssetKind::Derived => &["receipt", "transform", "inputs"],
            AssetKind::Preview => &["render"],
        };
        for (field, present) in has {
            let required = wants.contains(&field);
            if present != required {
                return Err(PackError::LedgerField { entry: self.path.clone(), kind: kind.as_str(), field, required });
            }
        }
        if let Some(method) = &self.method {
            let chars = len64(method.chars().count());
            if !(1..=MAX_METHOD_CHARS).contains(&chars) || method.chars().any(char::is_control) {
                return Err(PackError::BadLedger { field: "method" });
            }
        }
        if let Some(inputs) = &self.inputs {
            count("inputs", inputs.len(), 1, MAX_INPUTS)?;
            for input in inputs {
                input.validate()?;
                if input.path.as_deref().is_some_and(|p| p == self.path || p == LEDGER_PATH) {
                    return Err(PackError::LedgerInput { entry: self.path.clone() });
                }
            }
        }
        if let Some(render) = &self.render {
            render.validate()?;
        }
        Ok(())
    }
}

fn max_entries<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<LedgerEntry>, D::Error> {
    bounded(d, "ledger entries", MAX_LEDGER_ENTRIES)
}

fn max_earlier<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<EarlierVersion>, D::Error> {
    bounded(d, "earlier versions", MAX_EARLIER)
}

/// A content hash written as 64 lower-case hexadecimal digits, as the ledger's other hashes are.
pub(crate) mod hex_hash {
    use super::{Deserialize, Deserializer, Serialize, Serializer, Sha256};

    pub(crate) fn serialize<S: Serializer>(hash: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
        Sha256(*hash).serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        Sha256::deserialize(d).map(|h| h.0)
    }
}

fn max_other<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ItemId>, D::Error> {
    bounded(d, "other drawings", MAX_LEDGER_ENTRIES)
}

/// One content an earlier version of the pack had: what a map made with it names
/// ([`crate::PackKey`], without the id, which is this pack's).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarlierVersion {
    pub version: NonZeroU32,
    /// The pack's content hash then ([`crate::Pack::content_hash`]).
    #[serde(with = "hex_hash")]
    pub content_hash: [u8; 32],
    /// This pack's symbols whose `since` is this version or an earlier one, and which this content had
    /// drawn otherwise or not at all; by id, each once.
    #[serde(default, deserialize_with = "max_other", skip_serializing_if = "Vec::is_empty")]
    pub other: Vec<ItemId>,
    /// This pack's symbols whose `replaces` is this version or an earlier one, and which do not take the place of what this
    /// content had: by id, each once. One it had drawn the same is not among them: that is `since`'s to say.
    #[serde(default, deserialize_with = "max_other", skip_serializing_if = "Vec::is_empty")]
    pub apart: Vec<ItemId>,
}

impl EarlierVersion {
    /// What earlier versions are ordered by.
    pub fn key(&self) -> (NonZeroU32, [u8; 32]) {
        (self.version, self.content_hash)
    }
}

stored_struct! {
    /// `ledger.toml`: one `[[entry]]` per file of the pack but itself, sorted by path (see the
    /// [module](self) docs).
    #[doc = "Unstable: provisional schema (R4 S3), may change without migration until format 1."]
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Ledger via RawLedger = "RawLedger", checked |l| l.validate();
    {
        /// The pack's earlier versions, by version, then content hash: at most [`MAX_EARLIER`].
        #[serde(default, deserialize_with = "max_earlier", skip_serializing_if = "Vec::is_empty")]
        pub earlier: Vec<EarlierVersion>,
        #[serde(default, rename = "entry", deserialize_with = "max_entries", skip_serializing_if = "Vec::is_empty")]
        pub entries: Vec<LedgerEntry>,
    }
}

impl Ledger {
    /// The earlier versions in strictly increasing order; each entry valid, a `since` one of them; paths in
    /// strictly increasing byte order, and none the ledger itself.
    pub fn validate(&self) -> Result<(), PackError> {
        count("ledger entries", self.entries.len(), 0, MAX_LEDGER_ENTRIES)?;
        count("earlier versions", self.earlier.len(), 0, MAX_EARLIER)?;
        if !self.earlier.windows(2).all(|w| matches!(w, [a, b] if a.key() < b.key())) {
            return Err(PackError::BadLedger { field: "earlier" });
        }
        if !self.earlier.iter().all(|e| e.other.windows(2).all(|w| matches!(w, [a, b] if a < b))) {
            return Err(PackError::BadLedger { field: "other" });
        }
        if !self.earlier.iter().all(|e| e.apart.windows(2).all(|w| matches!(w, [a, b] if a < b))) {
            return Err(PackError::BadLedger { field: "apart" });
        }
        let mut previous: Option<&str> = None;
        for entry in &self.entries {
            entry.validate()?;
            if entry.since.is_some_and(|since| !self.earlier.iter().any(|e| e.version == since)) {
                return Err(PackError::BadLedger { field: "since" });
            }
            if entry.replaces.is_some_and(|from| !self.earlier.iter().any(|e| e.version == from)) {
                return Err(PackError::BadLedger { field: "replaces" });
            }
            if entry.path == LEDGER_PATH {
                return Err(PackError::LedgerListsItself);
            }
            if let Some(previous) = previous {
                match previous.cmp(entry.path.as_str()) {
                    std::cmp::Ordering::Less => {}
                    std::cmp::Ordering::Equal => return Err(PackError::LedgerDuplicate { entry: entry.path.clone() }),
                    std::cmp::Ordering::Greater => return Err(PackError::LedgerOrder { entry: entry.path.clone() }),
                }
            }
            previous = Some(&entry.path);
        }
        Ok(())
    }

    /// The entry of `path`, if the ledger has one.
    pub fn entry(&self, path: &str) -> Option<&LedgerEntry> {
        self.entries.binary_search_by(|e| e.path.as_str().cmp(path)).ok().and_then(|i| self.entries.get(i))
    }

    /// Whether this pack's symbol `item` is recorded as the same drawing in the pack `was`, one of
    /// its earlier contents listed (the caller has matched the pack's id).
    pub fn same_in(&self, was: &PackKey, item: &ItemId) -> bool {
        let recorded = self.recorded(was, item);
        recorded.is_some_and(|(then, now)| then.other.binary_search(item).is_err() && now.since.is_some_and(|since| since <= then.version))
    }

    /// Whether this pack's symbol `item` is declared to take the place of another drawing the pack `was` had under that id, one
    /// of its earlier contents listed (the caller has matched the pack's id). Not where it is the same drawing.
    pub fn replaces_in(&self, was: &PackKey, item: &ItemId) -> bool {
        let recorded = self.recorded(was, item);
        !self.same_in(was, item)
            && recorded.is_some_and(|(then, now)| then.apart.binary_search(item).is_err() && now.replaces.is_some_and(|from| from <= then.version))
    }

    /// The content `was` as it is listed, and the entry of the symbol `item`.
    fn recorded(&self, was: &PackKey, item: &ItemId) -> Option<(&EarlierVersion, &LedgerEntry)> {
        let then = self.earlier.iter().find(|e| e.version.get() == was.version && e.content_hash == was.content_hash)?;
        Some((then, self.entry(&format!("{SYMBOLS_ROOT}{item}.toml"))?))
    }

    /// Checks the ledger against the pack's files, given sorted by path and unique (as
    /// [`crate::Pack::load`] holds them, the ledger's own file among them): every file but the
    /// ledger has an entry and every entry a file, with the file's SHA-256; each local input of a
    /// derived entry is another file of the pack, with the hash it records. Pipeline inputs lie
    /// outside the pack and are the pipeline's to check.
    pub(crate) fn check_files(&self, files: &[(&str, &[u8])]) -> Result<(), PackError> {
        let mut files = files.iter().filter(|(path, _)| *path != LEDGER_PATH).peekable();
        let mut entries = self.entries.iter().peekable();
        loop {
            match (files.peek(), entries.peek()) {
                (None, None) => break,
                (Some((path, _)), None) => return Err(PackError::LedgerMissingEntry { entry: crate::pack::shown(path) }),
                (None, Some(entry)) => return Err(PackError::LedgerExtraEntry { entry: crate::pack::shown(&entry.path) }),
                (Some(&&(path, bytes)), Some(entry)) => match path.cmp(entry.path.as_str()) {
                    std::cmp::Ordering::Less => return Err(PackError::LedgerMissingEntry { entry: crate::pack::shown(path) }),
                    std::cmp::Ordering::Greater => return Err(PackError::LedgerExtraEntry { entry: crate::pack::shown(&entry.path) }),
                    std::cmp::Ordering::Equal => {
                        if Sha256::of(bytes) != entry.sha256 {
                            return Err(PackError::LedgerHash { entry: crate::pack::shown(path) });
                        }
                        files.next();
                        entries.next();
                    }
                },
            }
        }
        // Every path an entry names is now a file of the pack with the entry's hash, so a local
        // input checks against the entries.
        for entry in &self.entries {
            for input in entry.inputs.iter().flatten() {
                if let Some(path) = &input.path
                    && self.entry(path).is_none_or(|e| e.sha256 != input.sha256)
                {
                    return Err(PackError::LedgerInput { entry: crate::pack::shown(&entry.path) });
                }
            }
        }
        Ok(())
    }
}
