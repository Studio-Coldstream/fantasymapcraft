//! What a bundle reader refuses to exceed, and which builds read and write a version in development.

use fantasymapcraft_journal::MAX_CHECKPOINT;

use crate::FormatError;
use crate::zip::MAX_NAME;

/// The largest bundle: 1 GiB, the journal's largest checkpoint ([`MAX_CHECKPOINT`]), so every
/// bundle can be stored as checkpoint content. It is also below 4 GiB, so a map file needs no ZIP64.
pub const MAX_ARCHIVE_CEILING: u64 = MAX_CHECKPOINT as u64;
/// The most entries any limits admit.
pub const MAX_ENTRIES_CEILING: u64 = 64;

/// The caps of a bundle read, checked from the ZIP directory before any entry is read
/// ([`crate::zip`]): the file, its entry count, each entry and all entries together. An entry
/// and the total count unpacked bytes, so these are exactly the bytes handed to the document reader; the readers below
/// (`doc`, `brush-model`) cap each list, and rely on these byte caps for nested totals.
///
/// Built only through [`BundleLimits::new`] (or [`Default`]), which checks every value.
///
/// **The defaults are 128 MiB per entry, file and total, and 16 entries** (ours has 3, and there may be [`crate::bundle::MAX_EXTRAS`] more below `extra/`; any other is refused by its name). The V2/V3c
/// measurement map (250k coast vertices, 20k symbols, 100 rivers, 50 roads and realms) writes
/// 35,469,296 bytes of document JSON and a 35,469,902-byte bundle (#359). Twice either size,
/// rounded up to a power of two of MiB, is 128 MiB. Only the admission caps change; encoding
/// and recovery of smaller maps keep their bytes and behaviour.
///
/// These are byte bounds, not a memory budget: parsing JSON costs more than its bytes. By
/// estimate, not measurement: the smallest JSON element that makes `serde_json` and `doc`
/// allocate (`[]`, `""` or a one-digit number and its comma) is 2 to 3 bytes and becomes a 16- to
/// 24-byte vector, string or point, and vectors grow by doubling, so a document can take up to
/// about 16 times its bytes while it is read (about 2 GiB at the default entry cap), plus the
/// file itself; no admission check bounds that yet (#393). Larger limits, up to the ceilings, are
/// the caller's explicit choice; the defaults rise further only with peak-memory measurements on
/// real maps (architecture §6.1, finding 13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundleLimits {
    archive: u64,
    entries: u64,
    entry: u64,
    total: u64,
    name: usize,
}

impl Default for BundleLimits {
    /// 128 MiB file, 16 entries, 128 MiB per entry and in all.
    fn default() -> Self {
        Self { archive: 128 << 20, entries: 16, entry: 128 << 20, total: 128 << 20, name: MAX_NAME }
    }
}

impl BundleLimits {
    /// Limits of at most `archive` bytes of file, `entries` entries, `entry` bytes per entry and
    /// `total` bytes of entries in all. Each must be at least 1, `entry` at most `total`, `total`
    /// at most `archive`, `archive` at most [`MAX_ARCHIVE_CEILING`] and `entries` at most
    /// [`MAX_ENTRIES_CEILING`].
    pub fn new(archive: u64, entries: u64, entry: u64, total: u64) -> Result<Self, FormatError> {
        let field = if !(1..=MAX_ARCHIVE_CEILING).contains(&archive) {
            Some("archive limit")
        } else if !(1..=MAX_ENTRIES_CEILING).contains(&entries) {
            Some("entry count limit")
        } else if !(1..=archive).contains(&total) {
            Some("total limit")
        } else if !(1..=total).contains(&entry) {
            Some("entry limit")
        } else {
            None
        };
        match field {
            Some(field) => Err(FormatError::OutOfRange { field }),
            None => Ok(Self { archive, entries, entry, total, name: MAX_NAME }),
        }
    }

    /// The limits of an archive that is no map: a pack file ([`crate::fmpack`]), whose entries together may be larger than the file, and more.
    pub(crate) fn of_a_pack(archive: u64, entries: u64, entry: u64, total: u64, name: usize) -> Self {
        Self { archive, entries, entry, total, name }
    }

    pub fn max_name_bytes(&self) -> usize {
        self.name
    }

    pub fn max_archive_bytes(&self) -> u64 {
        self.archive
    }

    pub fn max_entries(&self) -> u64 {
        self.entries
    }

    pub fn max_entry_bytes(&self) -> u64 {
        self.entry
    }

    pub fn max_total_bytes(&self) -> u64 {
        self.total
    }
}

/// Which kind of build is reading or writing (architecture §6.0). A file marked unstable (all of
/// version 0, and version 1 while it is a draft) is for development only: a **release build**
/// neither reads nor writes it ([`FormatError::Unstable`]).
///
/// The build is `debug_assertions`: [`Build::CURRENT`] is `Release` in a build without them (the
/// `release` and `web-release` profiles), `Development` otherwise. A caller may ask for the
/// stricter policy ([`Build::Release`]), never for a looser one: a release build refuses such a file
/// whatever it is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    Development,
    Release,
}

impl Build {
    pub const CURRENT: Build = if cfg!(debug_assertions) { Build::Development } else { Build::Release };

    /// `Ok` if this policy, and the build it runs in, accept a file that is `unstable`, or is not.
    pub(crate) fn check(self, unstable: bool) -> Result<(), FormatError> {
        match (self, Build::CURRENT) {
            (Build::Development, Build::Development) => Ok(()),
            _ if !unstable => Ok(()),
            _ => Err(FormatError::Unstable),
        }
    }
}
