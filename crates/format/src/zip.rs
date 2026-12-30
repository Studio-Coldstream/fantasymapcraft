//! The map file's own minimal ZIP envelope: a deterministic writer and a strict reader that accepts
//! only the layout that writer produces.
//!
//! **Why our own.** `craft-zip` (architecture §1.4) pulls the `zip` crate, whose required
//! dependency `constant_time_eq` is licensed `CC0-1.0 OR MIT-0 OR Apache-2.0`, and `MIT-0` is not
//! on our list (`cargo xtask licences`). So this crate writes and reads this subset itself.
//!
//! **What is written.** Entries in the order given, each stored, or deflated (ZIP's method 8) where
//! the caller says so, with a local header, its bytes and nothing else: no extra fields, no data
//! descriptors, no comments, no ZIP64, no directories, no encryption, the same MS-DOS timestamp
//! (1980-01-01 00:00) on every entry, version 1.0 needed (2.0 for a deflated one) and 2.0 "made by"
//! (MS-DOS attributes, all zero). Then the central
//! directory and the end record, without a comment. So equal input gives equal bytes, and standard
//! ZIP tools open the files.
//!
//! **What is read.** Exactly that layout and nothing else; anything else is "not a map file"
//! ([`FormatError::NotAMap`]). We do not open ZIP files that other tools wrote. In order, before
//! any entry's bytes are looked at:
//!
//! 1. the file's length against [`BundleLimits::max_archive_bytes`];
//! 2. the end record: exactly the last 22 bytes, one disk, no comment, its entry count against
//!    [`BundleLimits::max_entries`], and a central directory that ends exactly where it starts;
//! 3. every central directory header: our fixed fields, a valid name ([`check_name`]), a size
//!    within [`BundleLimits::max_entry_bytes`] that is its size in the file when stored, and one its
//!    size in the file can unpack to ([`MAX_RATIO`]) when deflated, the sizes together within
//!    [`BundleLimits::max_total_bytes`], and local headers laid end to end from the start of the file
//!    up to the directory (so no entry overlaps, hides or is skipped);
//! 4. no two names that are equal or differ only in ASCII case.
//!
//! Only then each local header is compared field by field with its central header ([`directory`]), and each
//! entry's CRC-32 checked as it is opened ([`Held::open`]). A deflated entry is unpacked into exactly its declared size, and refused
//! when it gives more, gives less or ends before its bytes do, so the caps of step 3 are the bytes any
//! reader of the entries gets.

use std::borrow::Cow;
use std::collections::BTreeSet;

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

use crate::FormatError;
use crate::limits::BundleLimits;

/// The longest entry name in a map file, in bytes ([`BundleLimits::max_name_bytes`]).
pub const MAX_NAME: usize = 64;

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const END_SIG: u32 = 0x0605_4b50;
const LOCAL_LEN: usize = 30;
const CENTRAL_LEN: usize = 46;
const END_LEN: usize = 22;
/// ZIP's methods: stored, and deflated.
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// The most bytes a byte of a deflated entry can unpack to: DEFLATE's own limit (258 bytes from two bits).
pub const MAX_RATIO: u64 = 1032;
/// How hard deflated entries are packed: the fastest, which makes a large map five times smaller; harder takes
/// several times as long for a tenth more (R8 F1a).
const LEVEL: u8 = 1;
/// Version made by: 2.0, MS-DOS attribute compatibility (all attributes zero).
const MADE_BY: u16 = 20;
/// 1980-01-01, the earliest MS-DOS date: (year − 1980) << 9 | month << 5 | day.
const DOS_DATE: u16 = (1 << 5) | 1;
const DOS_TIME: u16 = 0;

fn not(what: &'static str) -> FormatError {
    FormatError::NotAMap { what }
}

/// One entry: its name, its bytes unpacked, and whether the file holds them deflated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub name: &'a str,
    pub data: Cow<'a, [u8]>,
    pub deflated: bool,
}

impl<'a> Entry<'a> {
    pub fn stored(name: &'a str, data: &'a [u8]) -> Entry<'a> {
        Entry { name, data: Cow::Borrowed(data), deflated: false }
    }

    pub fn deflated(name: &'a str, data: &'a [u8]) -> Entry<'a> {
        Entry { deflated: true, ..Entry::stored(name, data) }
    }
}

/// The version needed to extract an entry: 1.0 stored, 2.0 deflated.
fn needed(method: u16) -> u16 {
    if method == STORED { 10 } else { 20 }
}

/// `packed` unpacked into exactly `len` bytes, or `None` when it is not a deflated stream of that size that ends with
/// `packed`.
fn unpack(packed: &[u8], len: usize) -> Option<Vec<u8>> {
    let mut out = vec![0; len];
    let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
    let (status, read, written) = decompress(&mut DecompressorOxide::new(), packed, &mut out, 0, flags);
    (status == TINFLStatus::Done && read == packed.len() && written == len).then_some(out)
}

/// `Ok` if `name` is an entry name an archive may have: 1 to `max` bytes of printable
/// ASCII without `\`, `:` or spaces, relative (no leading `/`), with no empty, `.` or `..` part and no
/// trailing `/` (no directories).
pub fn check_name(name: &str, max: usize) -> Result<(), FormatError> {
    let ok = !name.is_empty()
        && name.len() <= max
        && name.bytes().all(|b| b.is_ascii_graphic() && b != b'\\' && b != b':')
        && name.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
    if ok { Ok(()) } else { Err(not("an entry name is not a plain relative path")) }
}

/// `Ok` if no two names are equal or differ only in ASCII case.
fn check_unique<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), FormatError> {
    let mut seen = BTreeSet::new();
    for name in names {
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(not("two entries have the same name"));
        }
    }
    Ok(())
}

fn len64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// The bytes an entry takes before the central directory: its local header, name and data.
fn local_size(name: &str, data: &[u8]) -> Option<u64> {
    len64(LOCAL_LEN).checked_add(len64(name.len()))?.checked_add(len64(data.len()))
}

/// Writes `entries`, in their order, as a ZIP archive that [`read`] with `limits` accepts: refused
/// past any of the limits, or for a bad or repeated name, before anything is written (deflated
/// entries are packed first, once their sizes unpacked are known to be within the limits).
pub fn write(entries: &[Entry<'_>], limits: &BundleLimits) -> Result<Vec<u8>, FormatError> {
    write_packed(entries, limits, LEVEL)
}

/// [`write`], its deflated entries packed as hard as `level` says (1 to 10).
pub(crate) fn write_packed(entries: &[Entry<'_>], limits: &BundleLimits, level: u8) -> Result<Vec<u8>, FormatError> {
    if len64(entries.len()) > limits.max_entries() {
        return Err(FormatError::TooManyEntries { max: limits.max_entries() });
    }
    let too_large = |what| FormatError::TooLarge { what, max: limits.max_archive_bytes() };
    let mut total: u64 = 0;
    for e in entries {
        check_name(e.name, limits.max_name_bytes())?;
        if len64(e.data.len()) > limits.max_entry_bytes() {
            return Err(FormatError::TooLarge { what: "entry", max: limits.max_entry_bytes() });
        }
        total = total.checked_add(len64(e.data.len())).ok_or(too_large("file"))?;
    }
    check_unique(entries.iter().map(|e| e.name))?;
    if total > limits.max_total_bytes() {
        return Err(FormatError::TooLarge { what: "entries together", max: limits.max_total_bytes() });
    }
    let held: Vec<Cow<'_, [u8]>> =
        entries.iter().map(|e| if e.deflated { Cow::Owned(compress_to_vec(&e.data, level)) } else { Cow::Borrowed(&*e.data) }).collect();
    let mut size = len64(END_LEN);
    for (e, held) in entries.iter().zip(&held) {
        let central = len64(CENTRAL_LEN).checked_add(len64(e.name.len())).ok_or(too_large("file"))?;
        size = local_size(e.name, held).and_then(|l| l.checked_add(central)).and_then(|n| size.checked_add(n)).ok_or(too_large("file"))?;
    }
    if size > limits.max_archive_bytes() {
        return Err(too_large("file"));
    }
    let capacity = usize::try_from(size).map_err(|_| too_large("file"))?;
    // Every size and offset is within the archive limit, which is below 4 GiB ([`BundleLimits`]).
    let u32_of = |n: u64| u32::try_from(n).map_err(|_| too_large("file"));
    let u16_of = |n: usize| u16::try_from(n).map_err(|_| not("an entry name is too long"));

    let mut out = Vec::with_capacity(capacity);
    let mut central = Vec::new();
    for (e, held) in entries.iter().zip(&held) {
        let offset = u32_of(len64(out.len()))?;
        let method = if e.deflated { DEFLATED } else { STORED };
        let crc = crc32fast::hash(&e.data);
        let (packed, len) = (u32_of(len64(held.len()))?, u32_of(len64(e.data.len()))?);
        let name_len = u16_of(e.name.len())?;
        // Local header.
        put32(&mut out, LOCAL_SIG);
        for v in [needed(method), 0, method, DOS_TIME, DOS_DATE] {
            put16(&mut out, v);
        }
        for v in [crc, packed, len] {
            put32(&mut out, v);
        }
        put16(&mut out, name_len);
        put16(&mut out, 0);
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(held);
        // Central directory header.
        put32(&mut central, CENTRAL_SIG);
        for v in [MADE_BY, needed(method), 0, method, DOS_TIME, DOS_DATE] {
            put16(&mut central, v);
        }
        for v in [crc, packed, len] {
            put32(&mut central, v);
        }
        for v in [name_len, 0, 0, 0, 0] {
            put16(&mut central, v);
        }
        put32(&mut central, 0);
        put32(&mut central, offset);
        central.extend_from_slice(e.name.as_bytes());
    }
    let count = u16::try_from(entries.len()).map_err(|_| FormatError::TooManyEntries { max: limits.max_entries() })?;
    let directory_at = u32_of(len64(out.len()))?;
    let directory_len = u32_of(len64(central.len()))?;
    out.extend_from_slice(&central);
    put32(&mut out, END_SIG);
    for v in [0, 0, count, count] {
        put16(&mut out, v);
    }
    put32(&mut out, directory_len);
    put32(&mut out, directory_at);
    put16(&mut out, 0);
    Ok(out)
}

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Little-endian fields of `bytes`, each read refused as truncation when it reaches past the end.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn slice(&self, at: usize, len: usize) -> Result<&'a [u8], FormatError> {
        at.checked_add(len).and_then(|end| self.0.get(at..end)).ok_or(not("the file is cut short"))
    }

    fn u16(&self, at: usize) -> Result<u16, FormatError> {
        let b = self.slice(at, 2)?.try_into().map_err(|_| not("the file is cut short"))?;
        Ok(u16::from_le_bytes(b))
    }

    fn u32(&self, at: usize) -> Result<u32, FormatError> {
        let b = self.slice(at, 4)?.try_into().map_err(|_| not("the file is cut short"))?;
        Ok(u32::from_le_bytes(b))
    }
}

/// What a central directory header says about its entry.
struct Central<'a> {
    name: &'a str,
    method: u16,
    crc: u32,
    packed: u32,
    len: u32,
    offset: usize,
}

/// An entry as the file holds it, its headers checked and its bytes not looked at.
#[derive(Clone, Copy, Debug)]
pub struct Held<'a> {
    pub name: &'a str,
    pub deflated: bool,
    /// Its size unpacked.
    pub len: usize,
    crc: u32,
    bytes: &'a [u8],
}

impl<'a> Held<'a> {
    /// Its bytes, unpacked: exactly [`Held::len`] of them, with its checksum, or refused.
    pub fn open(&self) -> Result<Cow<'a, [u8]>, FormatError> {
        let damaged = || FormatError::Checksum { entry: self.name.to_owned() };
        let data = if self.deflated { Cow::Owned(unpack(self.bytes, self.len).ok_or_else(damaged)?) } else { Cow::Borrowed(self.bytes) };
        if crc32fast::hash(&data) == self.crc { Ok(data) } else { Err(damaged()) }
    }
}

/// The stored entry whose local header is at `at` of `bytes`, read without the directory (which a later version may lay out
/// another way, or which lies past the bytes read), and where the next one starts. `None` when there is none, whole.
pub fn stored_at(bytes: &[u8], at: usize) -> Option<(Entry<'_>, usize)> {
    let f = Fields(bytes);
    let fixed = [f.u16(at.checked_add(4)?).ok()?, f.u16(at.checked_add(6)?).ok()?, f.u16(at.checked_add(8)?).ok()?];
    let (crc, packed, len) = (f.u32(at.checked_add(14)?).ok()?, f.u32(at.checked_add(18)?).ok()?, f.u32(at.checked_add(22)?).ok()?);
    let (name_len, extra) = (usize::from(f.u16(at.checked_add(26)?).ok()?), f.u16(at.checked_add(28)?).ok()?);
    if f.u32(at).ok()? != LOCAL_SIG || fixed != [needed(STORED), 0, STORED] || packed != len || extra != 0 || name_len > MAX_NAME {
        return None;
    }
    let name_at = at.checked_add(LOCAL_LEN)?;
    let data_at = name_at.checked_add(name_len)?;
    let name = std::str::from_utf8(f.slice(name_at, name_len).ok()?).ok()?;
    let len = usize::try_from(len).ok()?;
    let data = f.slice(data_at, len).ok()?;
    (crc32fast::hash(data) == crc).then_some((Entry::stored(name, data), data_at.checked_add(len)?))
}

/// The entries of `bytes`, in their order and all unpacked: [`directory`], then [`Held::open`] of each.
pub fn read<'a>(bytes: &'a [u8], limits: &BundleLimits) -> Result<Vec<Entry<'a>>, FormatError> {
    directory(bytes, limits)?.iter().map(|h| Ok(Entry { name: h.name, data: h.open()?, deflated: h.deflated })).collect()
}

/// The size of the archive `bytes` were every entry stored: what its entries take in memory, about.
pub fn unpacked_size(bytes: &[u8], limits: &BundleLimits) -> Result<u64, FormatError> {
    let grown = |h: &Held<'_>| len64(h.len).saturating_sub(len64(h.bytes.len()));
    Ok(directory(bytes, limits)?.iter().map(grown).fold(len64(bytes.len()), u64::saturating_add))
}

/// The entries of `bytes`, in their order, if it is laid out exactly as [`write`] does and within
/// `limits` (see the [module](self) docs for the order of the checks). Nothing is unpacked.
pub fn directory<'a>(bytes: &'a [u8], limits: &BundleLimits) -> Result<Vec<Held<'a>>, FormatError> {
    if len64(bytes.len()) > limits.max_archive_bytes() {
        return Err(FormatError::TooLarge { what: "file", max: limits.max_archive_bytes() });
    }
    let f = Fields(bytes);
    let end_at = bytes.len().checked_sub(END_LEN).ok_or(not("the file is cut short"))?;
    if f.u32(end_at)? != END_SIG {
        return Err(not("the end record is not at the end"));
    }
    let (disk, directory_disk, here, count) = (f.u16(end_at + 4)?, f.u16(end_at + 6)?, f.u16(end_at + 8)?, f.u16(end_at + 10)?);
    if disk != 0 || directory_disk != 0 || here != count || f.u16(end_at + 20)? != 0 {
        return Err(not("the end record is not a single-disk record without a comment"));
    }
    if u64::from(count) > limits.max_entries() {
        return Err(FormatError::TooManyEntries { max: limits.max_entries() });
    }
    let directory_len = usize::try_from(f.u32(end_at + 12)?).map_err(|_| not("the directory is too large"))?;
    let directory_at = usize::try_from(f.u32(end_at + 16)?).map_err(|_| not("the directory is too large"))?;
    if directory_at.checked_add(directory_len) != Some(end_at) {
        return Err(not("the directory does not end at the end record"));
    }

    // The central directory, checked whole before any entry is read.
    let mut centrals: Vec<Central<'a>> = Vec::with_capacity(usize::from(count));
    let mut at = directory_at;
    let mut next_local: usize = 0;
    let mut total: u64 = 0;
    for _ in 0..count {
        if f.u32(at)? != CENTRAL_SIG {
            return Err(not("a directory header is missing"));
        }
        let fixed = [f.u16(at + 4)?, f.u16(at + 6)?, f.u16(at + 8)?, f.u16(at + 10)?, f.u16(at + 12)?, f.u16(at + 14)?];
        let method = fixed[3];
        if !matches!(method, STORED | DEFLATED) || fixed != [MADE_BY, needed(method), 0, method, DOS_TIME, DOS_DATE] {
            return Err(not("an entry is packed another way, encrypted or not written by this format"));
        }
        let (crc, packed, len) = (f.u32(at + 16)?, f.u32(at + 20)?, f.u32(at + 24)?);
        let name_len = usize::from(f.u16(at + 28)?);
        let rest = [f.u16(at + 30)?, f.u16(at + 32)?, f.u16(at + 34)?, f.u16(at + 36)?];
        if rest != [0; 4] || f.u32(at + 38)? != 0 {
            return Err(not("an entry has extra fields, a comment or attributes"));
        }
        let fits = if method == STORED { packed == len } else { u64::from(len) <= u64::from(packed).saturating_mul(MAX_RATIO) };
        if !fits {
            return Err(not("an entry's two sizes disagree"));
        }
        if u64::from(len) > limits.max_entry_bytes() {
            return Err(FormatError::TooLarge { what: "entry", max: limits.max_entry_bytes() });
        }
        total = total.checked_add(u64::from(len)).ok_or(not("the entries are too large"))?;
        if total > limits.max_total_bytes() {
            return Err(FormatError::TooLarge { what: "entries together", max: limits.max_total_bytes() });
        }
        if name_len > limits.max_name_bytes() {
            return Err(not("an entry name is not a plain relative path"));
        }
        let offset = usize::try_from(f.u32(at + 42)?).map_err(|_| not("an entry is out of place"))?;
        if offset != next_local {
            return Err(not("the entries are not laid end to end"));
        }
        let name = std::str::from_utf8(f.slice(at + CENTRAL_LEN, name_len)?).map_err(|_| not("an entry name is not a plain relative path"))?;
        check_name(name, limits.max_name_bytes())?;
        let len_usize = usize::try_from(packed).map_err(|_| not("an entry is too large"))?;
        next_local = LOCAL_LEN
            .checked_add(name_len)
            .and_then(|n| n.checked_add(len_usize))
            .and_then(|n| n.checked_add(offset))
            .ok_or(not("an entry is out of place"))?;
        centrals.push(Central { name, method, crc, packed, len, offset });
        at = at.checked_add(CENTRAL_LEN + name_len).ok_or(not("the directory is too large"))?;
    }
    if at != end_at || next_local != directory_at {
        return Err(not("the directory and the entries do not fill the file exactly"));
    }
    check_unique(centrals.iter().map(|c| c.name))?;

    // Each entry's local header agrees with the directory.
    let mut entries = Vec::with_capacity(centrals.len());
    for c in centrals {
        let at = c.offset;
        let fixed = [f.u16(at + 4)?, f.u16(at + 6)?, f.u16(at + 8)?, f.u16(at + 10)?, f.u16(at + 12)?];
        let sizes = [f.u32(at + 14)?, f.u32(at + 18)?, f.u32(at + 22)?];
        let names = [f.u16(at + 26)?, f.u16(at + 28)?];
        let name_len = c.name.len();
        if f.u32(at)? != LOCAL_SIG
            || fixed != [needed(c.method), 0, c.method, DOS_TIME, DOS_DATE]
            || sizes != [c.crc, c.packed, c.len]
            || usize::from(names[0]) != name_len
            || names[1] != 0
            || f.slice(at + LOCAL_LEN, name_len)? != c.name.as_bytes()
        {
            return Err(not("an entry's header disagrees with the directory"));
        }
        let size = |n: u32| usize::try_from(n).map_err(|_| not("an entry is too large"));
        let bytes = f.slice(at + LOCAL_LEN + name_len, size(c.packed)?)?;
        entries.push(Held { name: c.name, deflated: c.method == DEFLATED, len: size(c.len)?, crc: c.crc, bytes });
    }
    Ok(entries)
}
