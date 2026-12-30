//! The toy document: a counter map with large blobs, and the invocations applied to it.
//!
//! An invocation's group holds its id, then its edits (§3.5 "Results, not intentions": each record
//! says what changes, and replay only applies it). A counter edit adds to a counter, so a group
//! applied twice changes the document; a blob is written in chunks of up to [`CHUNK`] bytes, one
//! record each, so a large blob is a group of many records that can straddle sectors, tears and
//! segments. The document also lists the invocations applied, in order, so a test sees an
//! invocation applied twice even where its edits would hide it.
//!
//! [`Doc::hash`] is the document's semantic hash: equal documents, equal hashes.

use std::collections::BTreeMap;

use fantasymapcraft_journal::{InvocationId, Kind, Opened, RecoveredGroup};

use super::Violation;

/// The record kinds of the toy: an invocation's id, a counter edit, a blob chunk, and the
/// informational mark of a save.
pub const ID: u8 = Kind::FIRST_APP;
pub const ADD: u8 = Kind::FIRST_APP + 1;
pub const BLOB: u8 = Kind::FIRST_APP + 2;
pub const SAVED: u8 = Kind::FIRST_APP + 3;

/// The most bytes of a blob in one record.
pub const CHUNK: usize = 16 * 1024;

/// The magic of an encoded document.
const MAGIC: &[u8; 4] = b"TOY1";

/// One edit of the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Adds `delta` (wrapping) to counter `key`.
    Add { key: u8, delta: u64 },
    /// Replaces blob `key`.
    Blob { key: u8, bytes: Vec<u8> },
}

/// The toy document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doc {
    /// The invocations applied, in order.
    pub applied: Vec<InvocationId>,
    pub counters: BTreeMap<u8, u64>,
    pub blobs: BTreeMap<u8, Vec<u8>>,
}

fn kind(value: u8) -> Result<Kind, Violation> {
    Kind::app(value).ok_or_else(|| Violation::new(format!("kind {value} is reserved")))
}

/// The records of an invocation's group: its id, then its edits.
pub fn records(id: &InvocationId, edits: &[Edit]) -> Result<Vec<(Kind, Vec<u8>)>, Violation> {
    let mut out = vec![(kind(ID)?, id.as_bytes().to_vec())];
    for edit in edits {
        match edit {
            Edit::Add { key, delta } => out.push((kind(ADD)?, [&[*key][..], &delta.to_le_bytes()].concat())),
            Edit::Blob { key, bytes } => {
                let mut chunks = bytes.chunks(CHUNK).peekable();
                if chunks.peek().is_none() {
                    out.push((kind(BLOB)?, vec![*key, 1]));
                }
                for (i, chunk) in chunks.enumerate() {
                    out.push((kind(BLOB)?, [&[*key, u8::from(i == 0)][..], chunk].concat()));
                }
            }
        }
    }
    Ok(out)
}

/// A stroke's sealed input: its edits, encoded.
pub fn encode_edits(edits: &[Edit]) -> Vec<u8> {
    let mut out = Vec::new();
    for edit in edits {
        match edit {
            Edit::Add { key, delta } => {
                out.extend_from_slice(&[1, *key]);
                out.extend_from_slice(&delta.to_le_bytes());
            }
            Edit::Blob { key, bytes } => {
                out.extend_from_slice(&[2, *key]);
                out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes());
                out.extend_from_slice(bytes);
            }
        }
    }
    out
}

/// A little-endian reader over bytes the toy wrote.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).and_then(|b| b.first().copied())
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.take(8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
    }

    fn len(&mut self) -> Option<usize> {
        self.u32().and_then(|n| usize::try_from(n).ok())
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The edits of a sealed input.
pub fn decode_edits(bytes: &[u8]) -> Option<Vec<Edit>> {
    let mut r = Reader(bytes);
    let mut out = Vec::new();
    while !r.is_empty() {
        let (tag, key) = (r.u8()?, r.u8()?);
        out.push(match tag {
            1 => Edit::Add { key, delta: r.u64()? },
            2 => {
                let len = r.len()?;
                Edit::Blob { key, bytes: r.take(len)?.to_vec() }
            }
            _ => return None,
        });
    }
    Some(out)
}

impl Doc {
    /// Applies invocation `id` with its `edits`.
    pub fn apply(&mut self, id: &InvocationId, edits: &[Edit]) {
        self.applied.push(id.clone());
        for edit in edits {
            match edit {
                Edit::Add { key, delta } => {
                    let counter = self.counters.entry(*key).or_default();
                    *counter = counter.wrapping_add(*delta);
                }
                Edit::Blob { key, bytes } => {
                    self.blobs.insert(*key, bytes.clone());
                }
            }
        }
    }

    /// Replays a recovered group: an invocation's id and edits, or nothing for the journal's own
    /// groups (seals, tombstones) and the toy's save marks.
    pub fn replay(&mut self, group: &RecoveredGroup) -> Result<(), Violation> {
        let mut records = group.app_records().peekable();
        let Some(first) = records.peek() else {
            return Ok(());
        };
        if first.kind.get() == SAVED {
            return Ok(());
        }
        if first.kind.get() != ID {
            return Err(Violation::new(format!("group at {} does not start with an invocation id", first.seq)));
        }
        let id = InvocationId::new(first.payload.clone()).ok_or_else(|| Violation::new(format!("a bad invocation id at {}", first.seq)))?;
        records.next();
        self.applied.push(id);
        for record in records {
            let bad = || Violation::new(format!("a malformed record at {}", record.seq));
            let mut r = Reader(&record.payload);
            match record.kind.get() {
                ADD => {
                    let (key, delta) = (r.u8().ok_or_else(bad)?, r.u64().ok_or_else(bad)?);
                    let counter = self.counters.entry(key).or_default();
                    *counter = counter.wrapping_add(delta);
                }
                BLOB => {
                    let (key, first) = (r.u8().ok_or_else(bad)?, r.u8().ok_or_else(bad)?);
                    let blob = self.blobs.entry(key).or_default();
                    if first == 1 {
                        blob.clear();
                    }
                    blob.extend_from_slice(r.0);
                }
                _ => return Err(bad()),
            }
        }
        Ok(())
    }

    /// The document a recovered folder holds: its checkpoint's, then every replayed group applied.
    pub fn recovered(opened: &Opened) -> Result<Doc, Violation> {
        let mut doc = Doc::decode(&opened.checkpoint.payload).ok_or_else(|| Violation::new("the checkpoint's document does not decode"))?;
        for group in &opened.recovery.groups {
            doc.replay(group)?;
        }
        Ok(doc)
    }

    pub fn encode(&self) -> Vec<u8> {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&count(self.applied.len()));
        for id in &self.applied {
            out.extend_from_slice(&count(id.as_bytes().len()));
            out.extend_from_slice(id.as_bytes());
        }
        out.extend_from_slice(&count(self.counters.len()));
        for (key, value) in &self.counters {
            out.push(*key);
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&count(self.blobs.len()));
        for (key, bytes) in &self.blobs {
            out.push(*key);
            out.extend_from_slice(&count(bytes.len()));
            out.extend_from_slice(bytes);
        }
        out
    }

    /// An encoded document; the empty payload is the empty document (a map created with none).
    pub fn decode(bytes: &[u8]) -> Option<Doc> {
        if bytes.is_empty() {
            return Some(Doc::default());
        }
        let mut r = Reader(bytes);
        if r.take(4)? != MAGIC {
            return None;
        }
        let mut doc = Doc::default();
        for _ in 0..r.u32()? {
            let len = r.len()?;
            doc.applied.push(InvocationId::new(r.take(len)?.to_vec())?);
        }
        for _ in 0..r.u32()? {
            doc.counters.insert(r.u8()?, r.u64()?);
        }
        for _ in 0..r.u32()? {
            let key = r.u8()?;
            let len = r.len()?;
            doc.blobs.insert(key, r.take(len)?.to_vec());
        }
        r.is_empty().then_some(doc)
    }

    /// The semantic hash: FNV-1a over the encoding, which is canonical (ordered maps).
    pub fn hash(&self) -> u64 {
        self.encode().iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
    }

    /// How many times `id` was applied.
    pub fn count(&self, id: &InvocationId) -> usize {
        self.applied.iter().filter(|a| *a == id).count()
    }
}
