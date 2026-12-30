//! `HEAD`: the one file that says what the recovery folder holds (§3.5).
//!
//! It names the current checkpoint and its watermark, the `TxId` floor when it was published,
//! and the segments to replay after the watermark, in `Seq` order: every one sealed (with its
//! `last` record) but the last, which is active. It is replaced only whole, through
//! [`write_durable`](fantasymapcraft_base::io::write_durable), and every publication carries an
//! **epoch** one above the one it replaces, so a writer that finds another epoch than the one it
//! published knows another writer took the folder over.
//!
//! ```text
//! offset  size  field
//!  0      4     magic "FMH2"
//!  4      8     epoch, u64, from 1
//! 12      8     watermark: the checkpoint's Seq, u64
//! 20      8     TxId floor when published, u64; 0 for none
//! 28      1+n   checkpoint name: length n (1 to 255), UTF-8 bytes
//!  …      4     segment count, u32, 1 to MAX_SEGMENTS
//!  …            per segment: name (1+n), first Seq u64, state u8 (0 active, 1 sealed), last Seq u64 (0 if active)
//!  …      4     CRC-32C of every byte before it
//! ```
//!
//! Integers are little-endian. A new layout gets a new magic.
//!
//! **Versions.** The magic of `HEAD` is the version of the whole folder, since every reader reads
//! `HEAD` first. `FMH2` names segments of records `FMJ2`, with commit marks ([`crate::record`]);
//! `FMH1` had the same layout and named `FMJ1` segments. The bump is what keeps a reader of `FMH1`
//! from reading an `FMJ2` segment as a torn tail and dropping it at its next start: it refuses an
//! `FMH2` `HEAD`, as damaged, before it reads any segment. A whole `HEAD` with another version's
//! magic (`FMH` and another version byte, and a checksum that matches) is refused here with
//! [`crate::JournalError::OtherVersion`]: the folder is neither read further nor changed, and
//! nothing is created over it.

use fantasymapcraft_base::io::{IoRefusal, Name, RefusalKind};

use crate::codec::{Decoder, Encoder};
use crate::segment::SegmentRef;
use crate::seq::{Position, Seq, TxId};

const MAGIC: [u8; 4] = *b"FMH2";

/// The magic of another version of the folder's format, if `bytes` are a whole `HEAD` of one: its
/// magic (`FMH` and another version byte) and a checksum that matches, in the envelope every
/// version so far shares. A `HEAD` that fails either is damaged (a flipped version byte fails the
/// checksum); both are refused.
pub(crate) fn other_version(bytes: &[u8]) -> Option<[u8; 4]> {
    let magic = *bytes.first_chunk::<4>()?;
    (magic[..3] == MAGIC[..3] && magic != MAGIC && Decoder::open(bytes, magic).is_some()).then_some(magic)
}

/// The most segments one `HEAD` lists: at the 16 MB rollover size, far more journal than the
/// rotation schedule (§3.5) ever leaves between checkpoints.
pub const MAX_SEGMENTS: usize = 16_384;

/// The largest `HEAD` file: every segment with a name of the longest length.
pub(crate) const MAX_HEAD_BYTES: usize = 4 + 8 + 8 + 8 + 256 + 4 + MAX_SEGMENTS * (256 + 8 + 1 + 8) + 4;

const ACTIVE: u8 = 0;
const SEALED: u8 = 1;

/// The name of the `HEAD` file.
pub(crate) fn head_name() -> Result<Name, IoRefusal> {
    Name::new("HEAD")
}

/// What a `HEAD` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// One above the epoch of the `HEAD` it replaced; the first is 1.
    pub epoch: u64,
    /// The checkpoint file recovery loads first.
    pub checkpoint: Name,
    /// The checkpoint's watermark: the `Seq` its state includes every record up to.
    pub watermark: Seq,
    /// The `TxId` floor when this `HEAD` was published: at or above the checkpoint's.
    pub tx_floor: Option<TxId>,
    /// The segments holding every record after the watermark, in order: every one sealed but the
    /// last, which is active. Never empty.
    pub segments: Vec<SegmentRef>,
}

impl Head {
    /// Where replay starts: the watermark, with this `HEAD`'s floor.
    pub fn replay_from(&self) -> Position {
        Position { seq: self.watermark, tx_floor: self.tx_floor }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Encoder::new(MAGIC);
        out.u64(self.epoch);
        out.u64(self.watermark.get());
        out.u64(self.tx_floor.map_or(0, TxId::get));
        out.name(&self.checkpoint);
        out.u32(u32::try_from(self.segments.len()).unwrap_or(u32::MAX));
        for segment in &self.segments {
            out.name(&segment.name);
            out.u64(segment.first.get());
            match segment.last {
                Some(last) => {
                    out.u8(SEALED);
                    out.u64(last.get());
                }
                None => {
                    out.u8(ACTIVE);
                    out.u64(0);
                }
            }
        }
        out.finish()
    }

    /// The `HEAD` in `bytes`, if they are one whole and well formed: the checksum matches, the
    /// epoch is at least 1, and the segments are 1 to [`MAX_SEGMENTS`], all sealed but the last.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Head> {
        let mut d = Decoder::open(bytes, MAGIC)?;
        let epoch = d.u64().filter(|&e| e > 0)?;
        let watermark = Seq::new(d.u64()?);
        let tx_floor = TxId::new(d.u64()?);
        let checkpoint = d.name()?;
        let count = usize::try_from(d.u32()?).ok().filter(|n| (1..=MAX_SEGMENTS).contains(n))?;
        let mut segments = Vec::with_capacity(count);
        for i in 0..count {
            let name = d.name()?;
            let first = Seq::new(d.u64()?);
            let (state, last) = (d.u8()?, d.u64()?);
            let last = match (state, i + 1 == count) {
                (SEALED, false) => Some(Seq::new(last)),
                (ACTIVE, true) if last == 0 => None,
                _ => return None,
            };
            segments.push(SegmentRef { name, first, last });
        }
        d.is_done().then_some(Head { epoch, checkpoint, watermark, tx_floor, segments })
    }
}

/// Refuses a `HEAD` that could not be encoded so that [`Head::decode`] reads it back.
pub(crate) fn check_publishable(head: &Head) -> Result<(), IoRefusal> {
    let shape = head.segments.split_last().is_some_and(|(active, sealed)| active.last.is_none() && sealed.iter().all(|s| s.last.is_some()));
    if head.epoch == 0 || !shape || head.segments.len() > MAX_SEGMENTS {
        return Err(IoRefusal::new(
            RefusalKind::Io,
            format!("HEAD epoch {} would list {} segments, over the limit or out of shape", head.epoch, head.segments.len()),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(s: &str) -> Name {
        Name::new(s).unwrap()
    }

    fn sample() -> Head {
        Head {
            epoch: 7,
            checkpoint: name("cp-000012-7.fmc"),
            watermark: Seq::new(12),
            tx_floor: TxId::new(5),
            segments: vec![
                SegmentRef { name: name("seg-000010.fmj"), first: Seq::new(10), last: Some(Seq::new(20)) },
                SegmentRef { name: name("seg-000021-1.fmj"), first: Seq::new(21), last: None },
            ],
        }
    }

    #[test]
    fn a_head_decodes_to_what_was_encoded() {
        let head = sample();
        assert_eq!(Head::decode(&head.encode()), Some(head));
    }

    /// A damaged `HEAD` is refused whole: every flipped bit and every cut.
    #[test]
    fn every_flipped_bit_and_every_cut_is_refused() {
        let bytes = sample().encode();
        for at in 0..bytes.len() {
            for bit in 0..8 {
                let mut bad = bytes.clone();
                bad[at] ^= 1 << bit;
                assert_eq!(Head::decode(&bad), None, "flip of bit {bit} at byte {at}");
            }
            assert_eq!(Head::decode(&bytes[..at]), None, "cut at {at}");
        }
    }

    /// A checksum-valid `HEAD` whose shape is wrong is refused: no segment, an active one before
    /// the last, a sealed last one, epoch 0.
    #[test]
    fn checksum_valid_heads_out_of_shape_are_refused() {
        let mut no_segments = sample();
        no_segments.segments.clear();
        let mut active_first = sample();
        active_first.segments[0].last = None;
        let mut sealed_last = sample();
        sealed_last.segments[1].last = Some(Seq::new(30));
        let mut epoch_zero = sample();
        epoch_zero.epoch = 0;
        for (case, head) in
            [("no segment", no_segments), ("an active segment first", active_first), ("a sealed last segment", sealed_last), ("epoch 0", epoch_zero)]
        {
            assert!(check_publishable(&head).is_err(), "{case}: not published");
            assert_eq!(Head::decode(&head.encode()), None, "{case}: not read");
        }
    }
}
