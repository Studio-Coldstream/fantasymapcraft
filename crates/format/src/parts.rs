//! A patch larger than one journal record, written as the ordered **parts** of one journal group
//! (architecture §3.5 "a transaction with more is written as a group of several records"; plan
//! P1b-D3a), and assembled again before it is decoded and applied once.
//!
//! **Any patch kind** (D109): a patch is split as its encoded bytes ([`Patch::encode`]'s
//! `magic | version | JSON`), never by its meaning, so every variant, today's and later ones,
//! crosses records the same way. A patch that fits one record is written whole, as before: the
//! bytes of [`Patch::encode`], so the journals written before parts read and replay unchanged
//! ([`Patch::encode_records`] with [`MAX_PATCH_BYTES`] as its split).
//!
//! **Layout** of one part (version [`PART_VERSION`], little endian), [`PART_HEADER`] bytes then
//! the body:
//!
//! `magic "FMPP" | version u32 | index u32 | count u32 | total u64 | part_len u32 | digest [32] | body`
//!
//! `total` is the length of the patch's encoded bytes, `digest` their BLAKE3 hash, and the body of
//! part `index` is bytes `index · part_len ..` of them: exactly `part_len` bytes in every part but
//! the last, which holds the rest (1 to `part_len` bytes). So `count` is `⌈total / part_len⌉`,
//! at least 2 (a patch that fits one part is written whole) and at most [`MAX_PARTS`]; `total` is
//! at most [`MAX_PARTED_BYTES`], a journal group's payload.
//!
//! **Assembly** ([`Assembler`]): the parts of one patch follow each other in their group, in
//! index order, with nothing between them. Each is checked before its body is kept: its length,
//! magic and version, then that it continues the patch begun (its index the next one; its count,
//! total, part length and digest the first part's) and that its body has the length the layout
//! gives it. Bytes are kept only as they arrive, each part's at most `part_len`, so a hostile
//! `total` allocates nothing it does not carry. Once the last part is in, the digest is checked and
//! the bytes decoded as one patch ([`Patch::decode`]'s checks, within [`MAX_PARTED_BYTES`]). A group
//! that ends while a patch is still being assembled is refused ([`Assembler::finish`]): the journal
//! returns only whole groups (a torn one is dropped whole), so that is damage, never a torn tail.

use fantasymapcraft_base::blake3;
use fantasymapcraft_journal::{MAX_GROUP_BYTES, MAX_GROUP_RECORDS, MAX_PAYLOAD};

use crate::FormatError;
use crate::limits::Build;
use crate::patch::{MAX_PATCH_BYTES, Patch};

/// A part's magic.
pub const PART_MAGIC: [u8; 4] = *b"FMPP";
/// The part layout this build writes and reads.
pub const PART_VERSION: u32 = 0;
/// The bytes before a part's body.
pub const PART_HEADER: usize = 4 + 4 + 4 + 4 + 8 + 4 + 32;
/// The longest body of one part: one journal record's payload, less the header.
pub const MAX_PART_BODY: usize = MAX_PAYLOAD - PART_HEADER;
/// The most parts of one patch: the most records of a journal group.
pub const MAX_PARTS: u32 = MAX_GROUP_RECORDS;
/// The longest patch written in parts: a journal group's payload.
pub const MAX_PARTED_BYTES: usize = MAX_GROUP_BYTES;

/// A patch as journal record payloads: whole in one record, or in parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Records {
    /// The patch's bytes ([`Patch::encode`]'s), in one record.
    Whole(Vec<u8>),
    /// Its parts, in order, each one record.
    Parts(Vec<Vec<u8>>),
}

impl Records {
    /// The payload bytes of every record together.
    pub fn bytes(&self) -> usize {
        match self {
            Records::Whole(b) => b.len(),
            Records::Parts(parts) => parts.iter().map(Vec::len).fold(0, usize::saturating_add),
        }
    }

    /// How many records they are.
    pub fn count(&self) -> usize {
        match self {
            Records::Whole(_) => 1,
            Records::Parts(parts) => parts.len(),
        }
    }
}

/// The largest record [`Patch::encode_records`] writes with split `split`: `split` within
/// `PART_HEADER + 1 ..= MAX_PATCH_BYTES`.
pub fn record_limit(split: usize) -> usize {
    split.clamp(PART_HEADER + 1, MAX_PATCH_BYTES)
}

/// The payload bytes a patch of `len` encoded bytes takes as records with split `split`: `len`
/// when it fits one record, its parts with their headers otherwise; saturating.
pub fn stored_len(len: usize, split: usize) -> usize {
    let split = record_limit(split);
    if len <= split {
        return len;
    }
    let body = split - PART_HEADER;
    let count = len.div_ceil(body);
    len.saturating_add(count.saturating_mul(PART_HEADER))
}

fn malformed(what: &'static str) -> FormatError {
    FormatError::NotAMap { what }
}

impl Patch {
    /// The patch as journal record payloads: whole when its bytes fit a record of `split` bytes
    /// (clamped by [`record_limit`]; [`MAX_PATCH_BYTES`] in a journal, smaller only to test
    /// layouts), in parts otherwise (see the [module](self) docs). Refused in a release build and
    /// past [`MAX_PARTED_BYTES`] or [`MAX_PARTS`], before more than that is written.
    pub fn encode_records(&self, build: Build, split: usize) -> Result<Records, FormatError> {
        build.check(crate::bundle::DRAFT)?;
        self.records(split)
    }

    /// What [`Patch::encode_records`] checks, the codec's own size and shape (its bytes within
    /// [`MAX_PARTED_BYTES`], at most [`MAX_PARTS`] parts of `split`), without the build's
    /// policy: it keeps nothing, so a release build runs it too. For a check before an edit is
    /// staged in memory (`object.delete`'s restores, #203); writing the patch is still
    /// [`Patch::encode_records`]'s, which a release build refuses.
    pub fn check_records(&self, split: usize) -> Result<(), FormatError> {
        self.records(split).map(drop)
    }

    /// [`Patch::encode_records`] without the build's policy.
    fn records(&self, split: usize) -> Result<Records, FormatError> {
        let split = record_limit(split);
        let bytes = self.bytes_within(MAX_PARTED_BYTES, "patch in parts")?;
        if bytes.len() <= split {
            return Ok(Records::Whole(bytes));
        }
        let body = split - PART_HEADER;
        let count = u32::try_from(bytes.len().div_ceil(body)).ok().filter(|&n| n <= MAX_PARTS);
        let (Some(count), Ok(total), Ok(part_len)) = (count, u64::try_from(bytes.len()), u32::try_from(body)) else {
            return Err(FormatError::TooLarge { what: "patch in parts", max: u64::from(MAX_PARTS).saturating_mul(u64::try_from(body).unwrap_or(u64::MAX)) });
        };
        let digest = blake3::hash(&bytes);
        let parts = (0..count)
            .zip(bytes.chunks(body))
            .map(|(index, chunk)| {
                let mut out = Vec::with_capacity(PART_HEADER + chunk.len());
                out.extend_from_slice(&PART_MAGIC);
                out.extend_from_slice(&PART_VERSION.to_le_bytes());
                out.extend_from_slice(&index.to_le_bytes());
                out.extend_from_slice(&count.to_le_bytes());
                out.extend_from_slice(&total.to_le_bytes());
                out.extend_from_slice(&part_len.to_le_bytes());
                out.extend_from_slice(&digest);
                out.extend_from_slice(chunk);
                out
            })
            .collect();
        Ok(Records::Parts(parts))
    }
}

/// A part's header, read.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Header {
    index: u32,
    count: u32,
    total: u64,
    part_len: u32,
    digest: [u8; 32],
}

/// Reads a part's header, checking its length, magic and version before anything else, then the
/// build, as [`Patch::decode`] does.
fn header(part: &[u8], build: Build) -> Result<(Header, &[u8]), FormatError> {
    if part.len() > MAX_PAYLOAD {
        return Err(FormatError::TooLarge { what: "patch part", max: u64::try_from(MAX_PAYLOAD).unwrap_or(u64::MAX) });
    }
    let (head, body) = part.split_at_checked(PART_HEADER).ok_or(malformed("a patch part is cut short"))?;
    let (magic, rest) = head.split_at(4);
    if magic != PART_MAGIC {
        return Err(malformed("the record is not a patch part"));
    }
    let mut rest = rest;
    let mut word = |n: usize| -> Result<u64, FormatError> {
        let (w, r) = rest.split_at_checked(n).ok_or(malformed("a patch part is cut short"))?;
        rest = r;
        let mut b = [0u8; 8];
        b.get_mut(..n).ok_or(malformed("a patch part is cut short"))?.copy_from_slice(w);
        Ok(u64::from_le_bytes(b))
    };
    let version = u32::try_from(word(4)?).map_err(|_| malformed("a patch part is cut short"))?;
    if version != PART_VERSION {
        return Err(FormatError::UnknownVersion { version });
    }
    build.check(crate::bundle::DRAFT)?;
    let narrow = |v: u64| u32::try_from(v).map_err(|_| malformed("a patch part is cut short"));
    let (index, count, total, part_len) = (narrow(word(4)?)?, narrow(word(4)?)?, word(8)?, narrow(word(4)?)?);
    let digest: [u8; 32] = rest.try_into().map_err(|_| malformed("a patch part is cut short"))?;
    Ok((Header { index, count, total, part_len, digest }, body))
}

/// How long the patch is that `part` is a part of, as the part says it, so a reader can leave a large one alone.
pub fn whole_len(part: &[u8], build: Build) -> Result<usize, FormatError> {
    let (h, _) = header(part, build)?;
    usize::try_from(h.total).map_err(|_| malformed("a patch part gives a length outside its limits"))
}

/// The parts of the patch being assembled.
struct Open {
    first: Header,
    next: u32,
    bytes: Vec<u8>,
}

/// Assembles patches from their parts, record by record, through one journal group (see the
/// [module](self) docs). Start one per group; [`Assembler::finish`] at the group's end.
#[derive(Default)]
pub struct Assembler {
    open: Option<Open>,
}

impl Assembler {
    pub fn new() -> Assembler {
        Assembler::default()
    }

    /// Whether a patch's parts have begun and not ended.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Takes the next part of the group: the patch once this is its last part, `None` before.
    /// Refused, keeping nothing of it, when it does not continue the patch as the layout says.
    pub fn push(&mut self, part: &[u8], build: Build) -> Result<Option<Patch>, FormatError> {
        let (h, body) = header(part, build)?;
        let open = match self.open.take() {
            None => {
                if h.index != 0 {
                    return Err(malformed("a patch's parts do not start at its first"));
                }
                let total = usize::try_from(h.total).ok().filter(|&t| t <= MAX_PARTED_BYTES);
                let part_len = usize::try_from(h.part_len).ok().filter(|&l| (1..=MAX_PART_BODY).contains(&l));
                let (Some(total), Some(part_len)) = (total, part_len) else {
                    return Err(malformed("a patch part gives a length outside its limits"));
                };
                if !(2..=MAX_PARTS).contains(&h.count) || u32::try_from(total.div_ceil(part_len)).ok() != Some(h.count) {
                    return Err(malformed("a patch part's count does not follow from its lengths"));
                }
                Open { first: h, next: 0, bytes: Vec::new() }
            }
            Some(open) => {
                let same = Header { index: open.next, ..open.first };
                if h != same {
                    return Err(malformed("a patch part does not continue the patch before it"));
                }
                open
            }
        };
        let Open { first, next, mut bytes } = open;
        // The lengths were checked against their limits when the first part came.
        let (part_len, total) = (first.part_len as usize, first.total as usize);
        let want = if next + 1 < first.count { part_len } else { total - part_len * (first.count as usize - 1) };
        if body.len() != want {
            return Err(malformed("a patch part's body is not the length its place gives it"));
        }
        bytes.reserve_exact(want);
        bytes.extend_from_slice(body);
        let next = next + 1;
        if next < first.count {
            self.open = Some(Open { first, next, bytes });
            return Ok(None);
        }
        if blake3::hash(&bytes) != first.digest {
            return Err(malformed("a patch's parts do not give the bytes they were cut from"));
        }
        Patch::decode_within(&bytes, build, MAX_PARTED_BYTES, "patch in parts").map(Some)
    }

    /// `Ok` at the end of a group with no patch half assembled.
    pub fn finish(&self) -> Result<(), FormatError> {
        if self.is_open() { Err(malformed("a group ends before the last part of its patch")) } else { Ok(()) }
    }
}
