//! Checkpoints: the state at a watermark, which recovery loads before replaying the records after
//! it (§3.5, invariant D).
//!
//! The journal does not know the document schema: a checkpoint's payload is an opaque blob the
//! caller gives (the real one, the document with its bookkeeping, comes with `format`). The
//! journal wraps it with its watermark, the `TxId` floor and its own **books** at the watermark
//! (the invocation ledger and the unfinished sealed inputs, [`crate::ledger`], in a section with its
//! own version), writes it durably under a name no other checkpoint has, and names it in `HEAD`.
//!
//! ```text
//! offset  size  field
//!  0      4     magic "FMC2"
//!  4      8     watermark Seq, u64
//! 12      8     TxId floor, u64; 0 for none
//! 20      8     books length m, u64, at most MAX_BOOKS
//! 28      8     payload length n, u64, at most MAX_CHECKPOINT
//! 36      m     books (versioned; see crate::ledger)
//! 36+m    n     payload
//! 36+m+n  4     CRC-32C of every byte before it
//! ```
//!
//! `FMC1`, the layout before the books, had no books section; nothing written with it was ever
//! released, and it is refused like any other foreign file.

use fantasymapcraft_base::io::{IoRefusal, Name, Source};

use crate::codec::{Encoder, fill};
use crate::crc::Crc32c;
use crate::ledger::MAX_BOOKS;
use crate::seq::{Position, Seq, TxId};

const MAGIC: [u8; 4] = *b"FMC2";

/// The bytes before the books: magic, watermark, floor and the two lengths.
const HEADER_LEN: usize = 36;

/// The largest checkpoint payload, 1 GiB: a reader allocates no more than this (and only as the
/// bytes arrive), however long the file is or whatever its header claims. The writer refuses a
/// larger payload ([`crate::JournalError::CheckpointTooLarge`]), so every checkpoint it writes
/// reads back.
pub const MAX_CHECKPOINT: usize = 1 << 30;

/// How much of a section is read at a time, so a declared length allocates only what arrives.
const READ_CHUNK: usize = 64 * 1024;

/// A checkpoint: the caller's state at `at.seq`, which includes every record up to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// The watermark and the `TxId` floor when the checkpoint was written.
    pub at: Position,
    pub payload: Vec<u8>,
}

/// A checkpoint read back whole: the caller's part, and the books section, not decoded yet.
pub(crate) struct Read {
    pub checkpoint: Checkpoint,
    pub books: Vec<u8>,
}

impl Checkpoint {
    pub(crate) fn encode(at: Position, books: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = Encoder::new(MAGIC);
        out.u64(at.seq.get());
        out.u64(at.tx_floor.map_or(0, TxId::get));
        out.u64(u64::try_from(books.len()).unwrap_or(u64::MAX));
        out.u64(u64::try_from(payload.len()).unwrap_or(u64::MAX));
        out.bytes(books);
        out.bytes(payload);
        out.finish()
    }

    /// Reads the checkpoint in `source`, if it is one whole: the fixed header first (the magic, and
    /// lengths of at most [`MAX_BOOKS`] and [`MAX_CHECKPOINT`], checked before anything is
    /// allocated for them), then the declared books and payload a chunk at a time, the checksum,
    /// and nothing after it. `None` for a torn, corrupt, oversized or overlong file. It never reads
    /// more than the header, the declared sections, the checksum and one byte.
    pub(crate) fn read(source: &mut dyn Source) -> Result<Option<Read>, IoRefusal> {
        let mut header = [0u8; HEADER_LEN];
        if fill(source, &mut header)? < HEADER_LEN {
            return Ok(None);
        }
        let (magic, rest) = header.split_at(4);
        let words: Vec<u64> = rest.as_chunks::<8>().0.iter().map(|w| u64::from_le_bytes(*w)).collect();
        let (seq, floor, books_len, len) = match words.as_slice() {
            [seq, floor, books, len] => (*seq, *floor, *books, *len),
            _ => return Ok(None),
        };
        let bounded = |n: u64, max: usize| usize::try_from(n).ok().filter(|&n| n <= max);
        let (Some(books_len), Some(len)) = (bounded(books_len, MAX_BOOKS), bounded(len, MAX_CHECKPOINT)) else {
            return Ok(None);
        };
        if magic != MAGIC {
            return Ok(None);
        }
        let Some(books) = read_exact(source, books_len)? else {
            return Ok(None);
        };
        let Some(payload) = read_exact(source, len)? else {
            return Ok(None);
        };
        // The checksum, and one byte more to tell a file that goes on after it.
        let mut trailer = [0u8; 5];
        if fill(source, &mut trailer)? != 4 {
            return Ok(None);
        }
        let mut crc = Crc32c::new();
        crc.update(&header);
        crc.update(&books);
        crc.update(&payload);
        if trailer.get(..4) != Some(&crc.finish().to_le_bytes()[..]) {
            return Ok(None);
        }
        let at = Position { seq: Seq::new(seq), tx_floor: TxId::new(floor) };
        Ok(Some(Read { checkpoint: Checkpoint { at, payload }, books }))
    }
}

/// Reads `len` bytes a chunk at a time, so a declared length allocates only what arrives; `None`
/// if the source ends first.
fn read_exact(source: &mut dyn Source, len: usize) -> Result<Option<Vec<u8>>, IoRefusal> {
    let mut out = Vec::new();
    while out.len() < len {
        let start = out.len();
        let want = (len - start).min(READ_CHUNK);
        out.resize(start + want, 0);
        if fill(source, out.get_mut(start..).unwrap_or_default())? < want {
            return Ok(None);
        }
    }
    Ok(Some(out))
}

/// The name of the checkpoint at `watermark` that the `HEAD` of `epoch` names:
/// `cp-<watermark>-<epoch>.fmc`. Epochs only grow, so a new checkpoint never takes the name of
/// one a durable `HEAD` names.
pub(crate) fn checkpoint_name(watermark: Seq, epoch: u64) -> Result<Name, IoRefusal> {
    Name::new(&format!("cp-{:06}-{epoch}.fmc", watermark.get()))
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::io::RefusalKind;

    use super::*;

    /// A file: `bytes`, then endless filler; a read that would go past byte `limit` fails.
    struct Endless {
        bytes: Vec<u8>,
        limit: usize,
        at: usize,
    }

    impl Source for Endless {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
            if self.at + buf.len() > self.limit {
                return Err(IoRefusal::new(RefusalKind::Io, format!("read past byte {}", self.limit)));
            }
            for b in buf.iter_mut() {
                *b = self.bytes.get(self.at).copied().unwrap_or(0xA5);
                self.at += 1;
            }
            Ok(buf.len())
        }
    }

    /// A file that is exactly these bytes.
    struct Exact<'a>(&'a [u8]);

    impl Source for Exact<'_> {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
            let n = buf.len().min(self.0.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    fn read(bytes: &[u8]) -> Option<(Checkpoint, Vec<u8>)> {
        Checkpoint::read(&mut Exact(bytes)).unwrap().map(|r| (r.checkpoint, r.books))
    }

    /// A damaged checkpoint is refused whole: every flipped bit, every cut, and a byte after it.
    #[test]
    fn a_checkpoint_round_trips_and_every_flip_cut_and_trailing_byte_is_refused() {
        let at = Position { seq: Seq::new(41), tx_floor: TxId::new(9) };
        let bytes = Checkpoint::encode(at, b"books", b"toy document");
        assert_eq!(read(&bytes), Some((Checkpoint { at, payload: b"toy document".to_vec() }, b"books".to_vec())));
        for i in 0..bytes.len() {
            for bit in 0..8 {
                let mut bad = bytes.clone();
                bad[i] ^= 1 << bit;
                assert_eq!(read(&bad), None, "flip of bit {bit} at byte {i}");
            }
            assert_eq!(read(&bytes[..i]), None, "cut at {i}");
        }
        assert_eq!(read(&[bytes, vec![0]].concat()), None, "a byte after the checksum");
    }

    /// A header that declares more than a limit is refused once the header is read, before
    /// anything is allocated or read for the books or the payload; a file that goes on after its
    /// checksum is refused one byte past it, however much follows.
    #[test]
    fn an_oversized_or_endless_checkpoint_is_refused_without_reading_on() {
        let refused = |bytes: Vec<u8>, limit: usize| Checkpoint::read(&mut Endless { bytes, limit, at: 0 }).map(|r| r.is_none());
        for (field, max) in [(20..28, MAX_BOOKS), (28..36, MAX_CHECKPOINT)] {
            let mut huge = Checkpoint::encode(Position::ORIGIN, b"", b"");
            huge[field].copy_from_slice(&(max as u64 + 1).to_le_bytes());
            assert_eq!(refused(huge, HEADER_LEN), Ok(true), "refused on its header");
        }
        let small = Checkpoint::encode(Position::ORIGIN, &[3; 10], &[7; 100]);
        let limit = small.len() + 1;
        assert_eq!(refused(small, limit), Ok(true), "refused one byte past its checksum");
    }
}
