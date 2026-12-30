//! Segments: the append-only files records are written to (§3.5). Exactly one is active, appended
//! to by the writer; the others are sealed. Every segment starts with a session header.

use fantasymapcraft_base::io::{DirCap, IoRefusal, Name, RefusalKind, Sink};

use crate::record::{Frame, Kind, session_payload};
use crate::seq::{Seq, TxId};

/// How many names [`ActiveSegment::create`] tries for one first `Seq` before giving up.
const NAME_ATTEMPTS: u32 = 64;

/// How much [`copy_sealed`] reads and writes at a time.
const COPY_CHUNK: usize = 64 * 1024;

/// A segment as recovery needs it: what `HEAD` lists for it (§3.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentRef {
    pub name: Name,
    /// The `Seq` of its first record, its session header.
    pub first: Seq,
    /// For a sealed segment, the `Seq` of its last record: recovery reads exactly through it and
    /// requires every record up to it. `None` for the active segment, which recovery reads up to
    /// its end or its torn tail.
    pub last: Option<Seq>,
}

/// The name of a segment whose first record is `first`: `seg-<first>.fmj`, or
/// `seg-<first>-<attempt>.fmj` when an earlier attempt's file (a leftover of a crash) has the name.
pub fn segment_name(first: Seq, attempt: u32) -> Result<Name, IoRefusal> {
    match attempt {
        0 => Name::new(&format!("seg-{:06}.fmj", first.get())),
        n => Name::new(&format!("seg-{:06}-{n}.fmj", first.get())),
    }
}

/// A new, empty segment file for a first `Seq` of `first`, under a name no file has: an existing
/// file is never reused or removed (a leftover is retired with the files absent from `HEAD`).
fn create_unique(dir: &dyn DirCap, first: Seq) -> Result<(Name, Box<dyn Sink>), IoRefusal> {
    let mut taken = None;
    for attempt in 0..NAME_ATTEMPTS {
        let name = segment_name(first, attempt)?;
        match dir.create_new(&name) {
            Ok(sink) => return Ok((name, sink)),
            Err(e) if e.kind() == RefusalKind::AlreadyExists => taken = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(taken.unwrap_or_else(|| IoRefusal::new(RefusalKind::AlreadyExists, format!("no free segment name for Seq {first}"))))
}

/// Copies the first `len` bytes of `from` (all of it if shorter) into a new segment file under a
/// new name, and makes the copy and its name durable: the copy is sealed at `last`.
///
/// This is how a writer makes durable records it can read but whose sync failed: after a failed
/// sync, the system may have dropped the data from the disk for good while still serving it from
/// its cache, and a later sync of the same file may report success without saving it. Freshly
/// written bytes in a new file are synced like any others.
pub(crate) fn copy_sealed(dir: &dyn DirCap, from: &SegmentRef, len: u64, last: Seq) -> Result<SegmentRef, IoRefusal> {
    let mut source = dir.open_read(&from.name)?;
    let (name, mut sink) = create_unique(dir, from.first)?;
    let mut chunk = vec![0u8; COPY_CHUNK];
    let mut left = len;
    while left > 0 {
        let want = usize::try_from(left).map_or(COPY_CHUNK, |l| l.min(COPY_CHUNK));
        let n = source.read(chunk.get_mut(..want).unwrap_or_default())?;
        let Some(read) = chunk.get(..n).filter(|r| !r.is_empty()) else {
            break;
        };
        sink.write_all(read)?;
        left = left.saturating_sub(u64::try_from(n).unwrap_or(u64::MAX));
    }
    sink.sync_all()?;
    dir.sync()?;
    Ok(SegmentRef { name, first: from.first, last: Some(last) })
}

/// The active segment: an open, append-only file the writer owns.
pub(crate) struct ActiveSegment {
    pub name: Name,
    pub first: Seq,
    /// The open file; `None` while a write has it, and after that write was lost.
    pub sink: Option<Box<dyn Sink>>,
    /// The file's length as the writer counts it ([`crate::Writer::segment_len`]): a write counts
    /// whole once it is begun, also if it then fails.
    pub len: u64,
}

impl ActiveSegment {
    /// Creates a new segment under a name no file has, writes its session header (`Seq` `first`,
    /// carrying `tx_floor`), and makes the file, the header and the name durable (§3.5 "Durable
    /// primitives"). An existing file is never reused or removed: a leftover is retired with the
    /// files absent from `HEAD`.
    pub fn create(dir: &dyn DirCap, first: Seq, tx_floor: Option<TxId>) -> Result<Self, IoRefusal> {
        let mut header = Vec::new();
        let payload = session_payload(first, tx_floor);
        Frame { kind: Kind::SESSION, seq: first, tx: None, index: 0, count: 1, payload: &payload }.encode(&mut header);
        let (name, mut sink) = create_unique(dir, first)?;
        sink.write_all(&header)?;
        sink.sync_all()?;
        dir.sync()?;
        let len = u64::try_from(header.len()).unwrap_or(u64::MAX);
        Ok(Self { name, first, sink: Some(sink), len })
    }

    pub fn segment_ref(&self) -> SegmentRef {
        SegmentRef { name: self.name.clone(), first: self.first, last: None }
    }
}
