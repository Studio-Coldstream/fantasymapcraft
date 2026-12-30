//! The record frame: how one record is laid out in a segment, and how a reader tells a whole record
//! from a torn or corrupt one, reading as little as it can.
//!
//! ```text
//! offset  size  field
//!  0      4     magic "FMJ2"
//!  4      4     len      payload length, u32, at most MAX_PAYLOAD
//!  8      1     kind     Kind
//!  9      8     seq      Seq, u64
//! 17      8     tx       TxId of the record's group, u64; 0 for none
//! 25      4     index    position of the record in its group, u32
//! 29      4     count    records in the group, u32, 1 to MAX_GROUP_RECORDS
//! 33      len   payload
//! 33+len  4     crc      CRC-32C of every byte before it (header and payload)
//! ```
//!
//! Integers are little-endian. The checksum covers the header too, so a torn or flipped length,
//! `Seq` or group field is caught like a torn payload. A record's group is identified by its
//! transaction and its first `Seq` (`seq - index`), which is the transaction's `CommandId`.
//!
//! **The checksum departs from the design** (architecture §3.5 names a 128-bit blake3 digest):
//! blake3 depends on `constant_time_eq`, whose licence expression includes MIT-0, which is not on
//! this repository's list. CRC-32C detects every burst error up to 32 bits and every error of
//! fewer than a few bits in records of our size, and lets a random corruption through with a
//! probability of about 2⁻³². That risk is accepted for detecting torn and corrupt tails: a torn
//! tail must also pass the magic, length, kind, `Seq` and group checks. It is no protection
//! against deliberate modification, which the recovery folder, private to the app, does not need.
//!
//! **Session headers.** The first record of every segment is a journal record of kind
//! [`Kind::SESSION`], alone in its group and with no transaction: its payload is the segment's
//! first `Seq` and the `TxId` floor when the segment was started, both u64 (the floor 0 for none).
//!
//! **Commit marks.** The first record a group commit writes is a journal record of kind
//! [`Kind::COMMIT`], alone in its group, with no transaction and an empty payload; the commit's
//! groups follow it. So recovery can tell the groups of the last group commit, the only ones that
//! can be durable without having been acknowledged ([`crate::Recovery::unconfirmed`]). A header
//! of kind [`Kind::COMMIT`] that declares anything else is refused before its payload is read.
//!
//! **Versions.** `FMJ2` is this frame with commit marks. `FMJ1` was the same frame before them:
//! its segments have no marks, so recovery could not name their last commit's groups, and a reader
//! of `FMJ1` would take an `FMJ2` segment for a torn tail and drop it. That reader never gets to
//! the segments: the folder's `HEAD` is `FMH2` with them (`FMH1` with `FMJ1`), and it refuses an
//! `FMH2` `HEAD` before it reads anything else. A segment that starts with another
//! version's magic (`FMJ` and another version byte) is not read at all: recovery stops at it with
//! [`crate::Stop::OtherVersion`], and [`crate::open`] fails with
//! [`crate::JournalError::OtherVersion`], changing nothing, so the folder is kept and reported
//! (§3.5 "Other journals").
//!
//! **The books' records** ([`crate::ledger`] has their payloads): a ledger entry
//! ([`Kind::INVOCATION`]) is the first record of the group of the transaction it records; a sealed
//! input ([`Kind::SEALED_INPUT`]) and its tombstone ([`Kind::INPUT_TERMINAL`]) are each alone in a
//! group of their transaction.

use std::fmt;

use fantasymapcraft_base::io::{IoRefusal, Source};

use crate::crc::Crc32c;
use crate::seq::{Seq, TxId};

/// The magic of every record of this format; a new format gets a new magic, which differs from
/// this one in its last byte only (the version).
pub const MAGIC: [u8; 4] = *b"FMJ2";

/// Whether `magic` is the record magic of another version of this format.
pub(crate) fn is_other_version(magic: &[u8; 4]) -> bool {
    magic[..3] == MAGIC[..3] && *magic != MAGIC
}

/// The bytes before the payload.
pub const HEADER_LEN: usize = 33;

/// The bytes after the payload: the checksum.
pub const TRAILER_LEN: usize = 4;

/// The largest payload of one record (§3.5: a record is at most 16 MB). A transaction with more
/// is written as a group of several records.
pub const MAX_PAYLOAD: usize = 16 * 1024 * 1024;

/// The most records in one group.
pub const MAX_GROUP_RECORDS: u32 = 65_536;

/// The most payload bytes in one group, so recovery holds at most this much of a group it has not
/// seen the end of.
pub const MAX_GROUP_BYTES: usize = 256 * 1024 * 1024;

/// The payload length of a session header.
const SESSION_LEN: usize = 16;

/// How much of a payload the reader asks for at a time, so a length it has not yet verified
/// allocates no more than the bytes that actually arrive.
const READ_CHUNK: usize = 64 * 1024;

/// What a record's payload is. Kinds below [`Kind::FIRST_APP`] are reserved for the journal's own
/// records: the session header, the ledger entry, the sealed input, its tombstone and the commit
/// mark (0x06 and up stay free for later ones). [`crate::Writer::submit`] refuses reserved kinds from
/// callers, and recovery stops at a reserved kind it does not define.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Kind(u8);

impl Kind {
    /// The first kind callers may use.
    pub const FIRST_APP: u8 = 0x10;

    /// The session header that starts every segment.
    pub const SESSION: Kind = Kind(0x01);

    /// A ledger entry: the invocation a group's transaction answers, and its result (§3.5 `Header`).
    pub const INVOCATION: Kind = Kind(0x02);

    /// A long edit's complete input, logged at seal (§3.5 `SealedInput`).
    pub const SEALED_INPUT: Kind = Kind(0x03);

    /// The tombstone of a sealed input that will never commit: withdrawn or failed (§3.5
    /// `InputTerminal`).
    pub const INPUT_TERMINAL: Kind = Kind(0x04);

    /// The mark that starts every group commit.
    pub const COMMIT: Kind = Kind(0x05);

    /// A caller's kind, or `None` if `value` is reserved for the journal.
    pub fn app(value: u8) -> Option<Self> {
        (value >= Self::FIRST_APP).then_some(Self(value))
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    /// Whether this kind is reserved for the journal's own records.
    pub fn is_reserved(self) -> bool {
        self.0 < Self::FIRST_APP
    }

    /// Whether this kind is a caller's or one of the journal's that this version defines.
    fn is_known(self) -> bool {
        !self.is_reserved() || matches!(self, Self::SESSION | Self::INVOCATION | Self::SEALED_INPUT | Self::INPUT_TERMINAL | Self::COMMIT)
    }
}

/// Why a reader stopped at a record: it is torn (cut off) or corrupt.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Torn {
    /// The segment ends inside the record's header, payload or checksum.
    Truncated,
    /// The record does not start with [`MAGIC`].
    BadMagic,
    /// The length is over [`MAX_PAYLOAD`].
    BadLength,
    /// The checksum does not match the header and payload.
    BadChecksum,
    /// A reserved kind this version does not define.
    BadKind,
    /// The group fields do not fit the record or the records before it, or the group is over
    /// [`MAX_GROUP_RECORDS`] or [`MAX_GROUP_BYTES`].
    BadGroup,
    /// The segment ends, or the next group starts, before the last record of a group.
    IncompleteGroup,
    /// A session header is malformed or out of place, or a segment does not start with one.
    BadSession,
    /// A ledger entry, sealed input or tombstone is malformed or out of place in its group.
    BadBooks,
    /// A commit mark is not alone in its group, has a transaction or declares a payload.
    BadCommit,
}

impl fmt::Display for Torn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Torn::Truncated => "the segment ends inside a record",
            Torn::BadMagic => "a record does not start with the record magic",
            Torn::BadLength => "a record's length is over the limit",
            Torn::BadChecksum => "a record's checksum does not match",
            Torn::BadKind => "a record has a reserved kind this version does not know",
            Torn::BadGroup => "a record does not belong to the group before it",
            Torn::IncompleteGroup => "a group's last record is missing",
            Torn::BadSession => "a segment's session header is missing or malformed",
            Torn::BadBooks => "a ledger entry, sealed input or tombstone is malformed or out of place",
            Torn::BadCommit => "a commit mark is malformed",
        })
    }
}

/// A record frame to encode, borrowing its payload.
pub(crate) struct Frame<'a> {
    pub kind: Kind,
    pub seq: Seq,
    pub tx: Option<TxId>,
    pub index: u32,
    pub count: u32,
    pub payload: &'a [u8],
}

impl Frame<'_> {
    /// Appends this frame's bytes to `out`. The payload must be at most [`MAX_PAYLOAD`] bytes
    /// (checked by the writer before it encodes).
    pub fn encode(&self, out: &mut Vec<u8>) {
        let start = out.len();
        let len = u32::try_from(self.payload.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&len.to_le_bytes());
        out.push(self.kind.0);
        out.extend_from_slice(&self.seq.get().to_le_bytes());
        out.extend_from_slice(&self.tx.map_or(0, TxId::get).to_le_bytes());
        out.extend_from_slice(&self.index.to_le_bytes());
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(self.payload);
        let mut crc = Crc32c::new();
        crc.update(out.get(start..).unwrap_or_default());
        out.extend_from_slice(&crc.finish().to_le_bytes());
    }
}

/// The number of bytes a frame with `payload_len` payload bytes takes.
pub(crate) fn frame_len(payload_len: usize) -> usize {
    HEADER_LEN + payload_len + TRAILER_LEN
}

/// The payload of the session header of a segment starting at `first`.
pub(crate) fn session_payload(first: Seq, tx_floor: Option<TxId>) -> Vec<u8> {
    let mut out = Vec::with_capacity(SESSION_LEN);
    out.extend_from_slice(&first.get().to_le_bytes());
    out.extend_from_slice(&tx_floor.map_or(0, TxId::get).to_le_bytes());
    out
}

/// The `TxId` floor a whole session header carries, if it is well formed: alone in its group, of
/// no transaction, and naming its own `Seq` as the segment's first.
pub(crate) fn session_floor(header: &Header, payload: &[u8]) -> Result<Option<TxId>, Torn> {
    if header.kind != Kind::SESSION || header.count != 1 || header.tx.is_some() {
        return Err(Torn::BadSession);
    }
    let mut fields = Fields(payload);
    let (first, floor) = (fields.u64(), fields.u64());
    if payload.len() != SESSION_LEN || first != header.seq.get() {
        return Err(Torn::BadSession);
    }
    Ok(TxId::new(floor))
}

/// A record header that passed every check that needs no payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    pub len: usize,
    pub kind: Kind,
    pub seq: Seq,
    pub tx: Option<TxId>,
    pub index: u32,
    pub count: u32,
}

/// Checks a header: magic, length, kind and group fields, and a commit mark's shape (alone in its
/// group, of no transaction, with no payload), so a malformed mark costs no payload read. The
/// checksum comes with the payload.
fn parse_header(bytes: &[u8; HEADER_LEN]) -> Result<Header, Torn> {
    let (magic, rest) = bytes.split_at(4);
    if magic != MAGIC {
        return Err(Torn::BadMagic);
    }
    let mut fields = Fields(rest);
    let len = usize::try_from(fields.u32()).map_err(|_| Torn::BadLength)?;
    if len > MAX_PAYLOAD {
        return Err(Torn::BadLength);
    }
    let kind = Kind(fields.u8());
    if !kind.is_known() {
        return Err(Torn::BadKind);
    }
    let (seq, tx, index, count) = (Seq::new(fields.u64()), TxId::new(fields.u64()), fields.u32(), fields.u32());
    if count == 0 || count > MAX_GROUP_RECORDS || index >= count {
        return Err(Torn::BadGroup);
    }
    if kind == Kind::COMMIT && (len != 0 || tx.is_some() || count != 1) {
        return Err(Torn::BadCommit);
    }
    Ok(Header { len, kind, seq, tx, index, count })
}

/// Reads records from a segment one at a time: a fixed-size header, then the payload its length
/// declares, then the checksum. It never reads past the record it was asked for, and it allocates
/// a payload only as its bytes arrive.
pub(crate) struct FrameReader<'s> {
    source: &'s mut dyn Source,
    /// Bytes consumed so far: the offset of the next record.
    offset: u64,
    /// The header read by [`FrameReader::header`], whose payload comes next.
    pending: Option<[u8; HEADER_LEN]>,
    /// The magic of the last whole header read, valid or not.
    magic: [u8; 4],
}

impl<'s> FrameReader<'s> {
    pub fn new(source: &'s mut dyn Source) -> Self {
        Self { source, offset: 0, pending: None, magic: [0; 4] }
    }

    /// The magic of the last whole header [`FrameReader::header`] read, whether it passed or not.
    pub fn magic(&self) -> [u8; 4] {
        self.magic
    }

    /// The offset of the next record.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// The next record's header: `None` at the end of the segment, a [`Torn`] for a header that is
    /// cut off or fails its checks.
    pub fn header(&mut self) -> Result<Option<Result<Header, Torn>>, IoRefusal> {
        let mut bytes = [0u8; HEADER_LEN];
        let n = self.fill(&mut bytes)?;
        if n == 0 {
            return Ok(None);
        }
        if n < HEADER_LEN {
            return Ok(Some(Err(Torn::Truncated)));
        }
        if let Some(magic) = bytes.first_chunk::<4>() {
            self.magic = *magic;
        }
        let header = parse_header(&bytes);
        if header.is_ok() {
            self.pending = Some(bytes);
        }
        Ok(Some(header))
    }

    /// The payload of the record whose `header` was just read, once its checksum matches. On
    /// success the reader moves to the next record.
    pub fn payload(&mut self, header: &Header) -> Result<Result<Vec<u8>, Torn>, IoRefusal> {
        let Some(head) = self.pending.take() else {
            return Ok(Err(Torn::Truncated));
        };
        let mut payload = Vec::new();
        while payload.len() < header.len {
            let start = payload.len();
            let want = (header.len - start).min(READ_CHUNK);
            payload.resize(start + want, 0);
            let got = self.fill(payload.get_mut(start..).unwrap_or_default())?;
            if got < want {
                return Ok(Err(Torn::Truncated));
            }
        }
        let mut crc_bytes = [0u8; TRAILER_LEN];
        if self.fill(&mut crc_bytes)? < TRAILER_LEN {
            return Ok(Err(Torn::Truncated));
        }
        let mut crc = Crc32c::new();
        crc.update(&head);
        crc.update(&payload);
        if crc.finish().to_le_bytes() != crc_bytes {
            return Ok(Err(Torn::BadChecksum));
        }
        let len = u64::try_from(frame_len(header.len)).unwrap_or(u64::MAX);
        self.offset = self.offset.saturating_add(len);
        Ok(Ok(payload))
    }

    /// Reads until `buf` is full or the segment ends; returns the bytes read.
    fn fill(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
        let mut filled = 0;
        while let Some(rest) = buf.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            let n = self.source.read(rest)?;
            if n == 0 {
                break;
            }
            filled += n.min(rest.len());
        }
        Ok(filled)
    }
}

/// Reads little-endian integers; a short read (which the callers size against) yields zeros
/// instead of panicking.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0u8; N];
        if let Some((head, rest)) = self.0.split_first_chunk::<N>() {
            out = *head;
            self.0 = rest;
        }
        out
    }

    fn u8(&mut self) -> u8 {
        u8::from_le_bytes(self.take())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A [`Source`] over bytes in memory.
    pub struct Bytes<'a>(pub &'a [u8]);

    impl Source for Bytes<'_> {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
            let n = buf.len().min(self.0.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    /// The first record of `bytes`, whole and checked.
    pub fn decode(bytes: &[u8]) -> Result<(Header, Vec<u8>), Torn> {
        let mut source = Bytes(bytes);
        let mut reader = FrameReader::new(&mut source);
        let header = reader.header().unwrap().ok_or(Torn::Truncated)??;
        let payload = reader.payload(&header).unwrap()?;
        Ok((header, payload))
    }

    pub fn frame(kind: u8, seq: u64, tx: u64, index: u32, count: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        Frame { kind: Kind(kind), seq: Seq::new(seq), tx: TxId::new(tx), index, count, payload }.encode(&mut out);
        out
    }

    /// A frame as the format of `magic` writes it: this one's layout, with that magic.
    pub fn frame_with_magic(magic: [u8; 4], kind: u8, seq: u64, tx: u64, index: u32, count: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = frame(kind, seq, tx, index, count, payload);
        out[..4].copy_from_slice(&magic);
        let body = out.len() - TRAILER_LEN;
        let mut crc = Crc32c::new();
        crc.update(&out[..body]);
        out[body..].copy_from_slice(&crc.finish().to_le_bytes());
        out
    }

    fn sample(payload: &[u8]) -> Vec<u8> {
        frame(0x42, 7, 3, 1, 2, payload)
    }

    #[test]
    fn a_frame_decodes_to_what_was_encoded() {
        let payload = b"payload bytes";
        let (header, got) = decode(&sample(payload)).unwrap();
        assert_eq!(header, Header { len: payload.len(), kind: Kind(0x42), seq: Seq::new(7), tx: TxId::new(3), index: 1, count: 2 });
        assert_eq!(got, payload);
    }

    /// Every single-bit flip and every truncation of a frame is refused: a reader never takes a
    /// damaged record for a whole one.
    #[test]
    fn every_flipped_bit_and_every_cut_is_refused() {
        let bytes = sample(b"some payload, long enough to have a middle");
        for at in 0..bytes.len() {
            for bit in 0..8 {
                let mut bad = bytes.clone();
                bad[at] ^= 1 << bit;
                assert!(decode(&bad).is_err(), "flip of bit {bit} at byte {at}");
            }
            assert_eq!(decode(&bytes[..at]).err(), Some(Torn::Truncated), "cut at {at}");
        }
    }

    /// A hostile length is refused before anything is read or allocated for it.
    #[test]
    fn a_length_over_the_limit_is_refused() {
        let mut bytes = sample(b"x");
        bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode(&bytes).err(), Some(Torn::BadLength));
    }

    /// Frames with a correct checksum but impossible fields are refused all the same: a checksum
    /// says the bytes are what was written, not that what was written makes sense.
    #[test]
    fn checksum_valid_frames_with_bad_fields_are_refused() {
        let session = |first: u64, floor: u64| session_payload(Seq::new(first), TxId::new(floor));
        let cases = [
            ("no records in the group", frame(0x42, 7, 3, 0, 0, b"x"), Torn::BadGroup),
            ("index past the count", frame(0x42, 7, 3, 2, 2, b"x"), Torn::BadGroup),
            ("group over the record limit", frame(0x42, 7, 3, 0, MAX_GROUP_RECORDS + 1, b"x"), Torn::BadGroup),
            ("reserved kind 0", frame(0x00, 7, 3, 0, 1, b"x"), Torn::BadKind),
            ("undefined reserved kind", frame(Kind::FIRST_APP - 1, 7, 3, 0, 1, b"x"), Torn::BadKind),
        ];
        for (case, bytes, why) in cases {
            assert_eq!(decode(&bytes).err(), Some(why), "{case}");
        }
        let sessions = [
            ("in a transaction", frame(Kind::SESSION.0, 7, 3, 0, 1, &session(7, 2))),
            ("in a larger group", frame(Kind::SESSION.0, 7, 0, 0, 2, &session(7, 2))),
            ("naming another Seq", frame(Kind::SESSION.0, 7, 0, 0, 1, &session(8, 2))),
            ("short payload", frame(Kind::SESSION.0, 7, 0, 0, 1, &session(7, 2)[..8])),
        ];
        for (case, bytes) in sessions {
            let (header, payload) = decode(&bytes).unwrap();
            assert_eq!(session_floor(&header, &payload), Err(Torn::BadSession), "a session header {case}");
        }
        let (header, payload) = decode(&frame(Kind::SESSION.0, 7, 0, 0, 1, &session(7, 2))).unwrap();
        assert_eq!(session_floor(&header, &payload), Ok(TxId::new(2)), "a well-formed session header");
    }
}
