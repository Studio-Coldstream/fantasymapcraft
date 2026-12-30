//! A pack as one file, `.fmpack` (docs/pack-format.md §1): the map file's own archive ([`crate::zip`]) round a pack's files. Bytes in and bytes out.
//!
//! [`read`] checks, in order: from the file's first two entries alone, whether it is a pack and whether only a later program can read it
//! ([`needs_newer`]); the size of the file, its directory, and every size the directory gives, before a byte is unpacked; `mimetype` first
//! and `pack.toml` second, both stored, and the rest by path, each of a kind that a
//! pack has and within the limit of its kind; then, asking between any two files whether to go on, each file is unpacked
//! to just the size it was said to have, and the pack read ([`Pack::load_while`]), whose limits and rules are the pack's own. So a stranger's
//! file is refused before it can cost more than [`MAX_FILE_BYTES`] and the limits unpacked.
//!
//! [`write()`] makes the one file there is for a pack's files, whatever order they are given in, and only of files that [`read`] takes. A pack is
//! told by its content ([`Pack::content_hash`]), which this file is no part of.

use std::borrow::Cow;

use fantasymapcraft_pack::outside::Head;
use fantasymapcraft_pack::{PACK_FORMAT, Pack, PackError, PackLimits, head};

use crate::FormatError;
use crate::limits::BundleLimits;
use crate::zip::{self, Entry};

/// The content of a pack file's `mimetype`.
pub const MIMETYPE: &str = "application/vnd.coldstream.fantasymapcraft.pack+zip";
/// What a pack file's name ends in, after a dot.
pub const EXTENSION: &str = "fmpack";
/// The largest pack file.
pub const MAX_FILE_BYTES: u64 = fantasymapcraft_pack::list::MAX_PACKAGE_BYTES;
/// The longest path of a pack's file: the longest folder's name, an id and `.toml`.
pub const MAX_PATH: usize = 80;
/// The largest `pack.toml` there will ever be, whatever the format.
pub const MAX_MANIFEST_BYTES: u64 = 64 << 10;
/// The bytes of a file's start that hold its first two entries: [`says`] needs no more.
pub const HEAD_BYTES: u64 = MAX_MANIFEST_BYTES + 1024;
/// How hard a pack is packed: a file is made once and handed round, so it may take the time.
const LEVEL: u8 = 9;

const MIMETYPE_ENTRY: &str = "mimetype";
const MANIFEST_ENTRY: &str = "pack.toml";

/// What the pack file that `start` begins says of itself ([`HEAD_BYTES`] of it are enough); `None` where that is no pack file, and the
/// refusal where its `pack.toml` cannot be read.
pub fn says(start: &[u8]) -> Option<Result<Head, FormatError>> {
    let (mimetype, next) = zip::stored_at(start, 0)?;
    let (manifest, _) = zip::stored_at(start, next)?;
    let pack = mimetype.name == MIMETYPE_ENTRY && &*mimetype.data == MIMETYPE.as_bytes() && manifest.name == MANIFEST_ENTRY;
    pack.then(|| head(&manifest.data, MAX_MANIFEST_BYTES).map_err(FormatError::Pack))
}

/// The refusal of a pack file, or its first [`HEAD_BYTES`], that only a later program can read; `None` of any other.
pub fn needs_newer(start: &[u8]) -> Option<FormatError> {
    let head = says(start)?.ok()?;
    (head.format > PACK_FORMAT).then_some(FormatError::Pack(PackError::Newer { name: head.name, needs: head.needs }))
}

/// The archive limits of a pack held to `limits`.
fn archive(limits: &PackLimits) -> BundleLimits {
    let entry = limits.max_symbol_bytes.max(limits.max_toml_bytes).max(limits.max_ledger_bytes);
    // `mimetype` is an entry of the file and no file of the pack.
    let more = |n: u64, by: usize| n.saturating_add(u64::try_from(by).unwrap_or(u64::MAX));
    BundleLimits::of_a_pack(MAX_FILE_BYTES, more(limits.max_files, 1), entry, more(limits.max_total_bytes, MIMETYPE.len()), MAX_PATH)
}

/// A refusal of the archive, said of a pack.
fn of_a_pack(e: FormatError) -> FormatError {
    match e {
        FormatError::NotAMap { what } => FormatError::NotAPack { what },
        e => e,
    }
}

/// The pack in `bytes`, a pack file, held to `limits`; `go_on` is asked between any two of its files, and a no is [`PackError::Stopped`].
pub fn read(bytes: &[u8], limits: &PackLimits, go_on: &mut dyn FnMut() -> bool) -> Result<Pack, FormatError> {
    if let Some(newer) = needs_newer(bytes) {
        return Err(newer);
    }
    limits.validate().map_err(FormatError::Pack)?;
    let not = |what| FormatError::NotAPack { what };
    let held = zip::directory(bytes, &archive(limits)).map_err(of_a_pack)?;
    let [mimetype, manifest, rest @ ..] = held.as_slice() else { return Err(not("it has no pack.toml")) };
    if mimetype.name != MIMETYPE_ENTRY || mimetype.deflated || &*mimetype.open()? != MIMETYPE.as_bytes() {
        return Err(not("its first entry is not the type of a pack"));
    }
    if manifest.name != MANIFEST_ENTRY || manifest.deflated {
        return Err(not("its second entry is not pack.toml, stored"));
    }
    if !rest.windows(2).all(|w| matches!(w, [a, b] if a.name < b.name)) {
        return Err(not("its entries are not in the order of their names"));
    }
    // Each by the limit of its kind, before any is unpacked.
    for file in held.iter().skip(1) {
        let entry = || file.name.to_owned();
        let max = limits.of_file(file.name).ok_or_else(|| FormatError::Pack(PackError::UnknownEntry { entry: entry() }))?;
        if u64::try_from(file.len).map_or(true, |n| n > max) {
            return Err(FormatError::Pack(PackError::FileTooLarge { entry: entry(), max }));
        }
    }
    let mut files: Vec<(&str, Cow<'_, [u8]>)> = Vec::with_capacity(held.len());
    for file in held.iter().skip(1) {
        if !go_on() {
            return Err(FormatError::Pack(PackError::Stopped));
        }
        files.push((file.name, file.open()?));
    }
    let files: Vec<(&str, &[u8])> = files.iter().map(|(path, bytes)| (*path, &**bytes)).collect();
    Pack::load_while(&files, limits, go_on).map_err(FormatError::Pack)
}

/// The pack file of `files` (path, bytes) in any order, and the pack it holds.
pub fn write(files: &[(&str, &[u8])], limits: &PackLimits) -> Result<(Vec<u8>, Pack), FormatError> {
    let pack = Pack::load(files, limits).map_err(FormatError::Pack)?;
    let mut rest: Vec<&(&str, &[u8])> = files.iter().filter(|(path, _)| *path != MANIFEST_ENTRY).collect();
    rest.sort_unstable_by_key(|(path, _)| *path);
    let first = [(MIMETYPE_ENTRY, MIMETYPE.as_bytes())].into_iter().chain(files.iter().copied().filter(|(path, _)| *path == MANIFEST_ENTRY));
    let entries: Vec<Entry<'_>> =
        first.map(|(name, data)| Entry::stored(name, data)).chain(rest.into_iter().map(|(name, data)| Entry::deflated(name, data))).collect();
    let bytes = zip::write_packed(&entries, &archive(limits), LEVEL).map_err(of_a_pack)?;
    Ok((bytes, pack))
}
