//! The map bundle (architecture §6.1), bytes in and bytes out: version 1, a draft until it is frozen,
//! and version 0, which development builds still read.
//!
//! ```text
//! mimetype        stored first: application/vnd.coldstream.fantasymapcraft+zip
//! meta.json       { format, version, unstable?, uses?, app_version, created, modified, map_id, kind,
//!                   title, packs, seq_high_water, id_floor }
//! document.json   the map as `doc` writes it (layer tree, objects with their geometry inline,
//!                 paper, settings, look and pack references)
//! extra/…         none written yet: what can always be made again from the map, such as a picture of it
//! ```
//!
//! - **Geometry is inline** in `document.json`, which version 1 may deflate: the largest World map
//!   opens and saves in about 0.3 s that way, so no second encoding is kept (R8 F1a). A saved map's is deflated
//!   ([`write`]); a checkpoint's is stored ([`write_checkpoint`]), as it is written while the user works.
//! - **Packs are referenced, not embedded:** by exact id, version and content hash
//!   ([`fantasymapcraft_doc::PackRef`]), in the document and repeated in `meta.json`.
//! - **Dates** (`created`, `modified`) are Unix times in milliseconds, as `base::Clock` gives them:
//!   no calendar arithmetic is done here (the date library is a question with the owner).
//! - **Versions.** A file of a version above [`VERSION`], or one that uses a feature this build does not know
//!   ([`crate::uses`]), is refused untouched ([`FormatError::Newer`]). Files marked `unstable`, which all of version 0 are and version 1's are
//!   while it is a draft ([`DRAFT`]), are read and written only in development builds ([`Build`]). Version 0
//!   differs in nothing but that it stores its document. Files from before the map's type was chosen have another in
//!   `mimetype` ([`FORMER_MIMETYPE`]): read where files marked `unstable` are, and never written.
//! - **What is only made from the map** has a place below [`EXTRA`], so that it can come later and shut no older program out:
//!   a reader passes over it without reading it, and this writer writes none. Its names, number and sizes are checked as every
//!   entry's are.
//! - **Checkpoint content** (§3.5) is a bundle too: the map with its bookkeeping floors (`id_floor`,
//!   and `seq_high_water` = the checkpoint's watermark). The journal stores it opaquely, beside its
//!   own books (the invocation ledger and unfinished sealed inputs), which it encodes itself.
//!
//! Reading checks, in order: whether only a later program can read the file ([`needs_newer`], from its first two entries
//! alone); the ZIP envelope and its byte caps ([`crate::zip`]); `mimetype` first with
//! our type or the former one, then `meta.json`; its format and versions, before the rest of it is read; then
//! `document.json`, and nothing more but below [`EXTRA`]; the build; then all of `meta.json` and what it says about itself (the floor's
//! range, the stamp, the title's length, the packs' count and order, the features), all before the document is
//! parsed; then `document.json` through `doc`'s validated [`LoadedMap`]; and that the two agree.
//! The writer serializes each entry into a buffer that stops at the entry's cap. Writing is deterministic: the same map,
//! floors and stamp give the same bytes.

use fantasymapcraft_base::{MapId, ObjectId};
use fantasymapcraft_doc::map::{MAX_PACKS, MAX_TITLE};
use fantasymapcraft_doc::{Bookkeeping, DocError, Gathered, LoadedMap, Map, MapKind, PackRef};
use fantasymapcraft_journal::Seq;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::FormatError;
use crate::limits::{Build, BundleLimits};
use crate::uses::{self, FEATURES, Feature, FileFormat, Listed, Use};
use crate::zip::{self, Entry};

/// The bundle's MIME type, the content of its `mimetype` entry.
pub const MIMETYPE: &str = "application/vnd.coldstream.fantasymapcraft+zip";
/// The type that version 0 and the earlier drafts of version 1 had: a file with it is one of a version in development, whatever
/// else it says, and nothing writes it.
pub const FORMER_MIMETYPE: &str = "application/vnd.storytold.fantasymapcraft+zip";
/// `meta.json`'s `format`.
pub const FORMAT: &str = "fantasymapcraft.map";
/// The format version this build writes, and the newest it reads.
pub const VERSION: u32 = 1;
/// Whether version 1 is still a draft: its files are marked `unstable`, and no release build reads or
/// writes them. The owner made it final on 29 December 2026 (D388); a change after that is a new version.
pub const DRAFT: bool = false;
/// Whether this build writes map files, and opens the ones it writes: a release build does not while the version is a
/// draft.
pub const SAVES: bool = !DRAFT || matches!(Build::CURRENT, Build::Development);
/// The largest `meta.json`, in bytes. The largest one a valid map gives is about 80 KiB: 256
/// packs of at most about 260 bytes each (a 64-byte id, a version, 32 hash bytes as numbers), a
/// title of 1,024 bytes (at most 6 KiB escaped) and the fixed fields.
pub const MAX_META_BYTES: u64 = 128 * 1024;
/// The longest app version, in bytes.
pub const MAX_APP_VERSION: usize = 64;

/// The bytes of a file's start that hold its first two entries, whatever its version: [`needs_newer`] needs no more.
pub const HEAD_BYTES: u64 = MAX_META_BYTES + 1024;
/// Where the entries are that hold only what can be made again from the map.
pub const EXTRA: &str = "extra/";
/// The most entries below [`EXTRA`].
pub const MAX_EXTRAS: usize = 8;
/// The most bytes the entries below [`EXTRA`] unpack to together.
pub const MAX_EXTRA_BYTES: u64 = 8 << 20;
const MIMETYPE_ENTRY: &str = "mimetype";
const META_ENTRY: &str = "meta.json";
const DOCUMENT_ENTRY: &str = "document.json";

/// The bookkeeping that is not content (§2.1, §3.5) but must survive a save or a checkpoint: the
/// id allocator's floor and the highest journal `Seq` the file includes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Floors {
    /// Every id the map uses is below it.
    pub id_floor: u64,
    pub seq_high_water: Seq,
}

/// What wrote the file, and when: an app version (1 to [`MAX_APP_VERSION`] bytes of printable
/// ASCII) and Unix times in milliseconds. Built only through [`Stamp::new`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    app_version: String,
    created_ms: i64,
    modified_ms: i64,
}

impl Stamp {
    pub fn new(app_version: impl Into<String>, created_ms: i64, modified_ms: i64) -> Result<Self, FormatError> {
        let app_version = app_version.into();
        if app_version.is_empty() || app_version.len() > MAX_APP_VERSION || !app_version.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(FormatError::OutOfRange { field: "app_version" });
        }
        Ok(Self { app_version, created_ms, modified_ms })
    }

    pub fn app_version(&self) -> &str {
        &self.app_version
    }

    pub fn created_ms(&self) -> i64 {
        self.created_ms
    }

    pub fn modified_ms(&self) -> i64 {
        self.modified_ms
    }
}

/// `meta.json` as written and read (every field; unknown ones refused).
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Meta", description = "What a map file is, and which programs may read it.")]
pub(crate) struct MetaJson {
    /// Always the same: this is a map of FantasyMapCraft.
    #[schemars(extend("const" = FORMAT))]
    format: String,
    /// The version of the format the file is written in.
    #[schemars(range(min = 0, max = VERSION))]
    version: u32,
    /// Drafts of version 1 and version 0 had a second number: taken, and used for nothing here ([`Versions`] refuses it
    /// in a file that is final). Nothing writes it.
    #[serde(default, skip_serializing, rename = "min_reader")]
    #[schemars(skip)]
    _min_reader: Option<u32>,
    /// Set in a file of a version that was not final: only development programs read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unstable: bool,
    /// What the map uses that is newer than the first release of version 1; left out when that is nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = uses::MAX_USES))]
    uses: Vec<Use>,
    /// The program that wrote the file.
    #[schemars(regex(pattern = "^[!-~]{1,64}$"))]
    app_version: String,
    /// When the map was made, in milliseconds since 1970-01-01T00:00:00Z.
    created: i64,
    /// When the file was written, in the same way.
    modified: i64,
    /// As in the document, as are the next three.
    map_id: MapId,
    kind: MapKind,
    #[schemars(length(max = MAX_TITLE))]
    title: String,
    #[schemars(length(max = MAX_PACKS))]
    packs: Vec<PackRef>,
    /// The last change of the recovery journal that the file includes.
    seq_high_water: u64,
    /// Every counted id in the map is below it.
    #[schemars(range(min = 1))]
    id_floor: u64,
}

/// The fields of `meta.json` that say whether this build may read the rest; other fields are
/// skipped, so a newer file is refused for its version, not for a field it added.
#[derive(Deserialize)]
struct Versions {
    format: String,
    version: u32,
    #[serde(default)]
    min_reader: Option<serde::de::IgnoredAny>,
    #[serde(default)]
    unstable: bool,
    #[serde(default)]
    uses: Vec<Listed>,
    #[serde(default)]
    app_version: String,
    /// Not in `meta.json`: whether `mimetype` has the [`FORMER_MIMETYPE`].
    #[serde(skip)]
    former_type: bool,
}

/// Whether `text`, a `mimetype` entry's, is the [`FORMER_MIMETYPE`] and not [`MIMETYPE`]; `None` when it is neither, so that the
/// file is no map.
fn is_former_type(text: &[u8]) -> Option<bool> {
    [(MIMETYPE, false), (FORMER_MIMETYPE, true)].into_iter().find(|(ours, _)| text == ours.as_bytes()).map(|(_, former)| former)
}

/// What the first two entries of a map file say of its version, when `start` begins as every version's does (§5.3 of the
/// specification).
fn versions_at(start: &[u8]) -> Option<Versions> {
    let (mimetype, next) = zip::stored_at(start, 0)?;
    let (meta, _) = zip::stored_at(start, next)?;
    let former_type = is_former_type(&mimetype.data)?;
    if mimetype.name != MIMETYPE_ENTRY || meta.name != META_ENTRY || zip_len(&meta.data) > MAX_META_BYTES {
        return None;
    }
    let versions: Versions = serde_json::from_slice(&meta.data).ok()?;
    (versions.format == FORMAT).then_some(Versions { former_type, ..versions })
}

/// Whether `start`, a file's first bytes, begins as a map file of any version does: what is there is somebody's map, though this
/// build may not read it.
pub fn is_map_file(start: &[u8]) -> bool {
    zip::stored_at(start, 0).is_some_and(|(mimetype, _)| mimetype.name == MIMETYPE_ENTRY && is_former_type(&mimetype.data).is_some())
}

/// Which programs open the map file that `start` begins ([`HEAD_BYTES`] of it are enough); `None` where that is none.
pub fn format_of(start: &[u8]) -> Option<FileFormat> {
    let v = versions_at(start)?;
    let mut uses = Listed::ids(v.uses);
    uses.sort_unstable();
    let by = uses::Release::of(&v.app_version);
    Some(FileFormat { version: v.version, unstable: v.unstable, early_draft: v.min_reader.is_some() || v.former_type, uses, by })
}

/// [`FormatError::Newer`] when `start`, a map file or its first [`HEAD_BYTES`], says that only a later program can read it.
/// Only its first two entries are looked at, which every version writes alike (§5.3 of the specification): the rest may be
/// larger than this build reads, or laid out in a way it does not know.
pub fn needs_newer(start: &[u8]) -> Option<FormatError> {
    lacks(start, FEATURES)
}

/// [`needs_newer`] of a build that knows `known`.
fn lacks(start: &[u8], known: &[Feature]) -> Option<FormatError> {
    let v = versions_at(start)?;
    let needs = uses::unknown(&v.uses, &uses::read_by(known, v.unstable));
    (needs.is_some() || v.version > VERSION).then(|| FormatError::Newer {
        version: v.version,
        app_version: Stamp::new(v.app_version, 0, 0).map_or_else(|_| "?".to_owned(), |s| s.app_version),
        needs: needs.unwrap_or_default(),
    })
}

/// When the map file `bytes` was saved, by its own account and the clock of whoever saved it: a Unix time in milliseconds.
/// Read from its second entry alone, so it is `None` of what is no map file and may be told of a file that does not open.
pub fn saved_ms(bytes: &[u8]) -> Option<i64> {
    #[derive(Deserialize)]
    struct Saved {
        format: String,
        modified: i64,
    }
    let (_, next) = zip::stored_at(bytes, 0)?;
    let (meta, _) = zip::stored_at(bytes, next)?;
    if meta.name != META_ENTRY || zip_len(&meta.data) > MAX_META_BYTES {
        return None;
    }
    let saved: Saved = serde_json::from_slice(&meta.data).ok()?;
    (saved.format == FORMAT).then_some(saved.modified)
}

/// A bundle read back: the map, under fresh generations of the session's bookkeeping, its floors
/// and its stamp.
#[derive(Debug)]
pub struct Opened {
    pub map: Map,
    pub floors: Floors,
    pub stamp: Stamp,
    /// The groups of a draft's file whose layers lay apart, and that [`read`] put together (docs/map-format.md §5.7).
    pub gathered: Vec<Gathered>,
}

/// Writes `map` as a bundle, its document deflated, with `seq_high_water`, `stamp` and an id floor past both
/// `bk`'s and every id the map uses (a map can hold ids that `bk` did not hand out, such as a
/// paper sheet made elsewhere).
///
/// **What this writes, [`read`] with the same `limits` reads back:** everything the reader checks
/// is checked here first, and refused before anything is written: the build ([`Build`]), the map
/// as a whole ([`Map::validate`], [`Map::check_groups`]), `meta.json`'s size, and the ZIP caps ([`zip::write`] checks the
/// caps [`zip::read`] checks).
pub fn write(map: &Map, bk: &Bookkeeping, seq_high_water: Seq, stamp: &Stamp, limits: &BundleLimits, build: Build) -> Result<Vec<u8>, FormatError> {
    write_as(map, bk, (seq_high_water, stamp), limits, build, true, FEATURES)
}

/// [`write`], its document stored: several times larger, and written in half the time. Deflated all the same when the
/// archive would be past its limit stored, so a map that saves has a checkpoint.
pub fn write_checkpoint(map: &Map, bk: &Bookkeeping, seq_high_water: Seq, stamp: &Stamp, limits: &BundleLimits, build: Build) -> Result<Vec<u8>, FormatError> {
    write_as(map, bk, (seq_high_water, stamp), limits, build, false, FEATURES)
}

fn write_as(
    map: &Map,
    bk: &Bookkeeping,
    (seq_high_water, stamp): (Seq, &Stamp),
    limits: &BundleLimits,
    build: Build,
    deflated: bool,
    known: &[Feature],
) -> Result<Vec<u8>, FormatError> {
    build.check(DRAFT)?;
    map.validate()?;
    map.check_groups()?;
    if map.has_former() {
        return Err(FormatError::Inconsistent { field: "channels" });
    }
    crate::check_places(|| map.objects().iter().map(AsRef::as_ref))?;
    let past_map = map.max_id().map_or(Ok(1), |max| max.raw().checked_add(1).ok_or(DocError::Exhausted))?;
    let id_floor = bk.ids.floor().max(past_map);
    let m = map.meta();
    let uses = uses::used(map, known);
    uses::check(&uses)?;
    let meta = MetaJson {
        format: FORMAT.to_owned(),
        version: VERSION,
        _min_reader: None,
        unstable: DRAFT,
        uses,
        app_version: stamp.app_version.clone(),
        created: stamp.created_ms,
        modified: stamp.modified_ms,
        map_id: m.id,
        kind: m.kind,
        title: m.title.clone(),
        // Without their names, which would not fit beside the most packs in what every program can read.
        packs: map.packs().iter().cloned().map(PackRef::unnamed).collect(),
        seq_high_water: seq_high_water.get(),
        id_floor,
    };
    let meta = to_json_within(&meta, META_ENTRY, MAX_META_BYTES.min(limits.max_entry_bytes()))?;
    // The document gets what is left of the total once the other entries are in.
    let rest = limits.max_total_bytes().saturating_sub(zip_len(MIMETYPE.as_bytes())).saturating_sub(zip_len(&meta));
    let document = to_json_within(map, DOCUMENT_ENTRY, limits.max_entry_bytes().min(rest))?;
    let archive = |document| zip::write(&[Entry::stored(MIMETYPE_ENTRY, MIMETYPE.as_bytes()), Entry::stored(META_ENTRY, &meta), document], limits);
    if !deflated {
        match archive(Entry::stored(DOCUMENT_ENTRY, &document)) {
            Err(FormatError::TooLarge { .. }) => {}
            done => return done,
        }
    }
    archive(Entry::deflated(DOCUMENT_ENTRY, &document))
}

/// `Ok` if `floor` is a floor an id allocator can have: 1, or one past an allocated (not derived)
/// id.
fn check_floor(floor: u64) -> Result<(), FormatError> {
    let below = floor.checked_sub(1).ok_or(FormatError::Inconsistent { field: "id_floor" })?;
    if below == 0 || ObjectId::from_raw(below).is_some_and(|id| !id.is_derived()) { Ok(()) } else { Err(FormatError::Inconsistent { field: "id_floor" }) }
}

/// A buffer that refuses to grow past `max` bytes: serialization stops at the first write past it.
struct Capped {
    out: Vec<u8>,
    max: usize,
    over: bool,
}

impl std::io::Write for Capped {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.out.len().checked_add(buf.len()).is_none_or(|n| n > self.max) {
            self.over = true;
            return Err(std::io::Error::other("past the entry cap"));
        }
        self.out.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// `value` as JSON of at most `max` bytes, refused ([`FormatError::TooLarge`]) at the first byte
/// past it, so a value too large for its entry never takes more than `max` bytes of buffer.
fn to_json_within<T: Serialize + ?Sized>(value: &T, entry: &'static str, max: u64) -> Result<Vec<u8>, FormatError> {
    let mut sink = Capped { out: Vec::new(), max: usize::try_from(max).unwrap_or(usize::MAX), over: false };
    match serde_json::to_writer(&mut sink, value) {
        Ok(()) => Ok(sink.out),
        Err(_) if sink.over => Err(FormatError::TooLarge { what: entry, max }),
        Err(e) => Err(FormatError::parse(entry, &e)),
    }
}

/// `Ok` if the summary's own fields are ones a valid map can have: checked before the document is
/// parsed.
fn check_summary(meta: &MetaJson) -> Result<Stamp, FormatError> {
    check_floor(meta.id_floor)?;
    if zip_len(meta.title.as_bytes()) > MAX_TITLE {
        return Err(FormatError::Inconsistent { field: "title" });
    }
    let sorted = meta.packs.windows(2).all(|w| matches!(w, [a, b] if a.id < b.id));
    if u64::try_from(meta.packs.len()).unwrap_or(u64::MAX) > MAX_PACKS || !sorted {
        return Err(FormatError::Inconsistent { field: "packs" });
    }
    uses::check(&meta.uses)?;
    Stamp::new(meta.app_version.clone(), meta.created, meta.modified)
}

fn zip_len(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

/// `Ok` if `entry` is the one called `name`.
fn check_entry(entry: &zip::Held<'_>, name: &str) -> Result<(), FormatError> {
    match entry.name {
        n if n == name => Ok(()),
        META_ENTRY | DOCUMENT_ENTRY => Err(FormatError::NotAMap { what: "the entries are not in their order" }),
        other => Err(FormatError::UnknownEntry { entry: other.to_owned() }),
    }
}

/// `Ok` if `extras`, entries below [`EXTRA`], are as few, as small and as plainly named as those may be: `a-z`, `0-9`, `.`, `_`
/// and `-` after it, and no folder. They are not opened: a damaged one costs nobody the map.
fn check_extras(extras: &[zip::Held<'_>]) -> Result<(), FormatError> {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-');
    if extras.iter().any(|e| !e.name.strip_prefix(EXTRA).is_some_and(|name| !name.is_empty() && name.bytes().all(plain))) {
        return Err(FormatError::NotAMap { what: "an entry below extra/ is not plainly named" });
    }
    if extras.len() > MAX_EXTRAS {
        return Err(FormatError::NotAMap { what: "there are too many entries below extra/" });
    }
    let bytes = extras.iter().try_fold(0u64, |sum, e| sum.checked_add(u64::try_from(e.len).ok()?));
    if bytes.is_none_or(|bytes| bytes > MAX_EXTRA_BYTES) {
        return Err(FormatError::TooLarge { what: "extra/", max: MAX_EXTRA_BYTES });
    }
    Ok(())
}

/// Reads a bundle within `limits` (see the [module](self) docs for the order of the
/// checks). The map's objects get fresh generations from `bk`, whose id allocator is raised past
/// the file's floor and every id the map uses.
///
/// A refused file leaves `bk` as it was: every check runs first, and taking the map into the
/// session is all or nothing ([`LoadedMap::into_map`]).
///
/// A file that only a later program can read is refused before anything else is asked of it ([`needs_newer`]). Whoever opens
/// it must not write over it.
///
/// What is in a group lies together in the map read, also in a draft's file where it does not ([`Opened::gathered`]); a final
/// version's file where it does not is damaged.
pub fn read(bytes: &[u8], limits: &BundleLimits, build: Build, bk: &mut Bookkeeping) -> Result<Opened, FormatError> {
    let opened = read_as(bytes, limits, build, bk, FEATURES)?;
    let (map, gathered) = opened.map.with_groups_together();
    let map = if map.has_former() { map.without_former(bk)? } else { map };
    Ok(Opened { map, gathered, ..opened })
}

/// [`read`] of a recovery journal's checkpoint: a draft's groups stay as they lie, for the patches after it name places in that
/// list, and its settled runs keep what is gone, for the patches know them whole. Whoever has replayed them puts the groups together and takes that
/// out ([`Map::with_groups_together`], [`Map::without_former`]).
pub fn read_checkpoint(bytes: &[u8], limits: &BundleLimits, build: Build, bk: &mut Bookkeeping) -> Result<Opened, FormatError> {
    read_as(bytes, limits, build, bk, FEATURES)
}

/// [`read`] by a build that knows `known`.
fn read_as(bytes: &[u8], limits: &BundleLimits, build: Build, bk: &mut Bookkeeping, known: &[Feature]) -> Result<Opened, FormatError> {
    if bytes.is_empty() {
        return Err(FormatError::Empty);
    }
    if let Some(newer) = lacks(bytes, known) {
        return Err(newer);
    }
    let entries = zip::directory(bytes, limits)?;
    let (mimetype, meta, rest) = match entries.as_slice() {
        [a, b, rest @ ..] if a.name == MIMETYPE_ENTRY => (a, b, rest),
        [a, ..] if a.name != MIMETYPE_ENTRY => return Err(FormatError::NotAMap { what: "the first entry is not mimetype" }),
        _ => return Err(FormatError::MissingEntry { entry: META_ENTRY }),
    };
    let not_ours = FormatError::NotAMap { what: "the mimetype is not FantasyMapCraft's, or an entry that tells what the file is is packed" };
    // Its length first, so that a long one is not read.
    if mimetype.deflated || meta.deflated || ![MIMETYPE, FORMER_MIMETYPE].iter().any(|ours| ours.len() == mimetype.len) {
        return Err(not_ours);
    }
    let Some(former_type) = is_former_type(&mimetype.open()?) else { return Err(not_ours) };
    check_entry(meta, META_ENTRY)?;
    if u64::try_from(meta.len).unwrap_or(u64::MAX) > MAX_META_BYTES {
        return Err(FormatError::TooLarge { what: META_ENTRY, max: MAX_META_BYTES });
    }
    let summary = meta.open()?;

    let versions: Versions = serde_json::from_slice(&summary).map_err(|e| FormatError::parse(META_ENTRY, &e))?;
    if versions.format != FORMAT {
        return Err(FormatError::NotAMap { what: "meta.json does not name this format" });
    }
    // One above ours was refused as newer.
    if versions.version > VERSION {
        return Err(FormatError::UnknownVersion { version: versions.version });
    }
    if versions.min_reader.is_some() && !versions.unstable {
        return Err(FormatError::NotAMap { what: "min_reader is a field of versions in development" });
    }
    if former_type && !versions.unstable {
        return Err(FormatError::NotAMap { what: "the mimetype is one of versions in development" });
    }
    let known = uses::read_by(known, versions.unstable);
    let (document, more) = rest.split_first().ok_or(FormatError::MissingEntry { entry: DOCUMENT_ENTRY })?;
    check_entry(document, DOCUMENT_ENTRY)?;
    if !versions.unstable && (versions.version == 0 || DRAFT) {
        return Err(FormatError::NotAMap { what: "a file of a version in development must be marked unstable" });
    }
    if versions.version == 0 && document.deflated {
        return Err(FormatError::NotAMap { what: "a version-0 document is stored" });
    }
    build.check(versions.unstable)?;

    // Version 0 had three entries and no place for more.
    if let Some(entry) = more.iter().find(|e| versions.version == 0 || !e.name.starts_with(EXTRA)) {
        return Err(FormatError::UnknownEntry { entry: entry.name.to_owned() });
    }
    check_extras(more)?;
    let mut meta: MetaJson = serde_json::from_slice(&summary).map_err(|e| FormatError::parse(META_ENTRY, &e))?;
    // Everything the summary can say about itself, before the document is parsed.
    let stamp = check_summary(&meta)?;
    let text = document.open()?;
    let earlier = if versions.unstable { crate::former::document(&text) } else { None };
    let loaded: LoadedMap = serde_json::from_slice(earlier.as_deref().unwrap_or(&text)).map_err(|e| FormatError::parse(DOCUMENT_ENTRY, &e))?;
    if !versions.unstable {
        loaded.check_groups()?;
    }
    // By the name that only `former` gives it.
    if earlier.is_none() && loaded.has_former() {
        return Err(FormatError::Inconsistent { field: "channels" });
    }
    loaded.objects().try_for_each(|o| crate::check_plan(o.payload()))?;
    crate::check_places(|| loaded.objects())?;
    if loaded.max_content_id().is_some_and(|max| meta.id_floor <= max.raw()) {
        return Err(FormatError::Inconsistent { field: "id_floor" });
    }
    // Older writers omitted historical generation outputs. Repair only that omission;
    // a floor behind live content or payload references remains evidence of damage.
    if let Some(max) = loaded.max_id() {
        meta.id_floor = meta.id_floor.max(max.raw().checked_add(1).ok_or(DocError::Exhausted)?);
    }
    let m = loaded.meta();
    let field = if m.id != meta.map_id {
        Some("map_id")
    } else if m.kind != meta.kind {
        Some("kind")
    } else if m.title != meta.title {
        Some("title")
    } else if loaded.packs() != meta.packs.as_slice() || meta.packs.iter().any(|p| p.name.is_some()) {
        Some("packs")
    } else {
        None
    };
    if let Some(field) = field {
        return Err(FormatError::Inconsistent { field });
    }
    uses::agree(&meta.uses, &loaded, &known, versions.unstable)?;
    let floors = Floors { id_floor: meta.id_floor, seq_high_water: Seq::new(meta.seq_high_water) };
    // Every check has passed. Taking the map in is all or nothing (refused with `bk` unchanged
    // when its ids or generations cannot cover the map); only after it is the file's floor kept.
    let map = loaded.into_map(bk)?;
    bk.ids.raise_floor(meta.id_floor);
    Ok(Opened { map, floors, stamp, gathered: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A value past the cap is refused at the first byte past it: the buffer never holds more.
    #[test]
    fn json_past_its_cap_is_refused_without_buffering_past_it() {
        let value: Vec<u32> = (0..1000).collect();
        let full = serde_json::to_vec(&value).unwrap();
        let cap = u64::try_from(full.len()).unwrap();
        assert_eq!(to_json_within(&value, "x", cap).unwrap(), full, "exactly at the cap");
        let mut sink = Capped { out: Vec::new(), max: full.len() - 1, over: false };
        assert!(serde_json::to_writer(&mut sink, &value).is_err());
        assert!(sink.over && sink.out.len() < full.len());
        assert_eq!(to_json_within(&value, "x", cap - 1).unwrap_err(), FormatError::TooLarge { what: "x", max: cap - 1 });
    }

    /// A made-up later feature: a map that uses it lists it, so a program that knows it opens the file and any other is told what
    /// to get; the same program's map without it is written as before, for every program.
    #[test]
    fn only_a_map_that_uses_a_later_feature_lists_it() {
        use fantasymapcraft_base::{Limits, Seed};
        use fantasymapcraft_geom::{GridPoint, GridRect};
        const UPRIGHT: Feature = Feature { id: "upright-maps", name: "Upright maps", since: "1.3", used: |m| m.settings().map_scale.is_some() };
        const RAIN: Feature = Feature { id: "rain", name: "Rain", since: "1.4", used: |_| false };
        let meta = fantasymapcraft_doc::MapMeta {
            id: MapId::from_bytes([1; 16]),
            kind: MapKind::World,
            title: "Test".into(),
            extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(1024, 1024)),
            seed: Seed(1),
            grid: None,
            min_feature_mu: 0.5,
            limits: Limits::default(),
        };
        let mut bk = Bookkeeping::default();
        let plain = Map::new(meta, &mut bk).unwrap();
        let settings = fantasymapcraft_doc::MapSettings { map_scale: Some(2.0), ..plain.settings().clone() };
        let upright = plain.with_settings(settings).unwrap();
        let (stamp, limits, build) = (Stamp::new("later/1.4", 0, 0).unwrap(), BundleLimits::default(), Build::Development);
        let write = |map: &Map, known: &[Feature]| write_as(map, &bk, (Seq::new(1), &stamp), &limits, build, true, known).unwrap();
        let read = |bytes: &[u8], known: &[Feature]| read_as(bytes, &limits, build, &mut Bookkeeping::default(), known);
        let later = [RAIN, UPRIGHT];

        assert_eq!(write(&plain, &later), write(&plain, &[]), "nothing newer in it: the same file");
        let file = write(&upright, &later);
        assert_eq!(read(&file, &later).unwrap().map.semantic_hash(), upright.semantic_hash());
        let refused = read(&file, &[RAIN]).unwrap_err().to_string();
        assert!(refused.starts_with("This map was made with a newer FantasyMapCraft (1.3 or later; it uses upright maps)."), "{refused}");
        assert!(format_of(&file).unwrap().raises(&format_of(&write(&plain, &later)).unwrap()));
    }
}
