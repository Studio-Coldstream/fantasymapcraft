//! Where a map's file is saved to: looked at before it is written over, and held until it is written. The window's Save and
//! Save as, and `map.save`, all come through [`claim`], so they refuse alike.
//!
//! **Looked at.** A file already there is read whole: it must be a map this build reads, and what is written replaces that
//! very content and nothing else ([`Claim::found`], for [`SaveSnapshot::write_over`](crate::SaveSnapshot::write_over) and
//! [`Session::save_over`]). A new name is only taken if it is still free then. Nothing is made at the destination
//! meanwhile, so a program killed on the way leaves no empty file.
//!
//! **Changed elsewhere** (#1001). A person's own file that another program or computer has changed, a sync program say, is
//! not written over unasked: [`May::Unchanged`]. It is told by its content, so a new time alone is no change.
//!
//! **Later and older files** (D303, D304). A file only a later program reads is never written over ([`Unclaimed::Newer`]). One
//! that an older program reads and could no longer read once written over is not either, until a person agrees to that very
//! file being replaced ([`Raise`], [`Unclaimed::Older`]): it is told from the file, so also after a crash, for a map opened
//! from another file, and for whoever asks. What is no map to be saved, a picture say, goes over no map at all ([`no_map`]).
//!
//! **Held.** A map's file belongs to whoever holds that map's lock, its recovery folder's. The claim takes the lock of the map
//! it finds and keeps it, unless its caller says that it `holds` that very lock: that the file is a copy of the caller's own
//! map proves nothing, as another window may have the map open from another file. A caller with no locks to take, an editor
//! without a data folder, writes over only the very content it last read or wrote there itself.

use fantasymapcraft_base::io::{Found, IoRefusal, LockGuard, Name, RefusalKind, ReplaceTarget};
use fantasymapcraft_base::{MapId, Message, blake3};
use fantasymapcraft_format::{BundleLimits, FileFormat, bundle};

use crate::session::Session;

/// Which file already at the destination may be replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum May {
    /// None: only a new name is taken.
    New,
    /// Only what the caller knows it wrote.
    Known,
    /// Any map's, but the very map the caller knows only while it is as the caller knows it: its own file, which another
    /// program or computer may have changed ([`Unclaimed::NotAsKnown`]).
    Unchanged,
    /// Any map's.
    Any,
}

/// The format of the file to be written, and the one older file, by the hash of its bytes, that a person agreed to have replaced
/// by it though older programs can no longer open it then.
#[derive(Clone, Copy, Debug)]
pub struct Raise<'a> {
    pub to: &'a FileFormat,
    pub agreed: Option<[u8; 32]>,
}

impl Raise<'_> {
    /// Whether writing over the file that `start` begins, whose hash is `digest`, needs a person's consent first.
    fn unasked(self, start: &[u8], digest: [u8; 32]) -> Result<bool, Unclaimed> {
        let old = bundle::format_of(start).ok_or(Unclaimed::NotAMap)?;
        Ok(self.to.raises(&old) && self.agreed != Some(digest))
    }
}

/// Takes the lock of the map with the id given, without waiting.
pub type TakeLock<'a> = &'a dyn Fn(&Name) -> Result<Box<dyn LockGuard>, IoRefusal>;

/// The hold on a destination, until it is dropped.
pub struct Claim {
    found: Found,
    _lock: Option<Box<dyn LockGuard>>,
}

impl Claim {
    /// What was there: all that may be written over.
    pub fn found(&self) -> Found {
        self.found
    }
}

/// Why a destination is not claimed, and the file there left as it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Unclaimed {
    /// A file is there that may not be replaced ([`May`]).
    Taken,
    /// It is the map the caller knows, but no longer as the caller last read or wrote it: the hash of what is there. Once a
    /// person has agreed to that being written over, it is what the caller knows.
    NotAsKnown([u8; 32]),
    /// It is not a map file this build reads.
    NotAMap,
    /// Only a later program can read it: what that program is and why, by the file's name
    /// ([`FormatError::newer`](fantasymapcraft_format::FormatError::newer)).
    Newer(Message),
    /// An older program can read it and could not once it is written over: the hash of what is there, for [`Raise::agreed`].
    Older([u8; 32]),
    /// Its map is open elsewhere.
    Open,
    /// Whether its map is open elsewhere cannot be told, since the caller has no locks to ask, and it is not what the caller
    /// knows.
    NoLocks,
    /// Or because the lock was refused for another reason than that.
    Lock(IoRefusal),
    /// It changed while it was looked at.
    Changed,
    /// It could not be read.
    File(IoRefusal),
}

/// What a caller last read from a destination or wrote there: the map, and the BLAKE3 hash of the file's bytes.
pub type Known = (MapId, [u8; 32]);

/// Claims `target`. `known` is what the caller last read or wrote there; `holds` is the map whose lock the caller holds already; `lock`
/// takes another's; `raise` is what is to be written there.
pub fn claim(
    target: &ReplaceTarget,
    may: May,
    known: Option<Known>,
    holds: Option<MapId>,
    lock: Option<TakeLock<'_>>,
    raise: Raise<'_>,
) -> Result<Claim, Unclaimed> {
    let claimed =
        |found: Seen, lock| if found.older { Err(Unclaimed::Older(found.digest)) } else { Ok(Claim { found: Found::File(found.digest), _lock: lock }) };
    let seen = match look(target, may, known, raise)? {
        There::Nothing(found) => return Ok(Claim { found, _lock: None }),
        There::Map(seen) => seen,
    };
    let id = seen.id;
    if holds == Some(id) {
        return claimed(seen, None);
    }
    let Some(lock) = lock else {
        return if known == Some((id, seen.digest)) { claimed(seen, None) } else { Err(Unclaimed::NoLocks) };
    };
    let guard = Name::new(&id.to_string())
        .and_then(|name| lock(&name))
        .map_err(|e| if e.kind() == RefusalKind::Locked { Unclaimed::Open } else { Unclaimed::Lock(e) })?;
    // Again with the lock held: whoever held it may have saved there, this map or another.
    match look(target, may, known, raise)? {
        There::Map(again) if again.id == id => claimed(again, Some(guard)),
        _ => Err(Unclaimed::Changed),
    }
}

/// [`Unclaimed::Newer`] when only a later program can read the file at `target`, which `start` begins.
fn newer(target: &ReplaceTarget, start: &[u8]) -> Option<Unclaimed> {
    let name = target.name.as_str();
    let stem = name.rfind('.').filter(|at| *at > 0).and_then(|at| name.get(..at)).unwrap_or(name);
    bundle::needs_newer(start).and_then(|e| e.newer(stem)).map(Unclaimed::Newer)
}

/// The map in a file.
struct Seen {
    id: MapId,
    /// The hash of the file's bytes.
    digest: [u8; 32],
    /// Whether nobody agreed to it being replaced by what an older program cannot read.
    older: bool,
}

/// What is at a destination.
enum There {
    /// No file, or one with nothing in it, as an interrupted save may leave ([`fantasymapcraft_format::FormatError::Empty`]):
    /// nobody's map, and nothing to lose.
    Nothing(Found),
    Map(Seen),
}

/// What is at `target`.
fn look(target: &ReplaceTarget, may: May, known: Option<Known>, raise: Raise<'_>) -> Result<There, Unclaimed> {
    let limits = BundleLimits::default();
    let mut source = match target.dir.open_read(&target.name) {
        Ok(source) => source,
        Err(e) if e.kind() == RefusalKind::NotFound => return Ok(There::Nothing(Found::Nothing)),
        // Something is there all the same.
        Err(_) if may == May::New => return Err(Unclaimed::Taken),
        Err(e) => return Err(Unclaimed::File(e)),
    };
    if may == May::New {
        return Err(Unclaimed::Taken);
    }
    let (mut bytes, mut chunk) = (Vec::new(), vec![0u8; 64 << 10]);
    loop {
        let n = source.read(&mut chunk).map_err(Unclaimed::File)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(chunk.get(..n).ok_or(Unclaimed::NotAMap)?);
        if bytes.len() as u64 > limits.max_archive_bytes() {
            return Err(newer(target, &bytes).unwrap_or(Unclaimed::NotAMap));
        }
    }
    let digest = blake3::hash(&bytes);
    match known {
        Some((id, known)) if known == digest => return Ok(There::Map(Seen { id, digest, older: raise.unasked(&bytes, digest)? })),
        _ if may == May::Known => return Err(Unclaimed::Taken),
        _ if bytes.is_empty() => return Ok(There::Nothing(Found::File(digest))),
        _ => {}
    }
    if let Some(newer) = newer(target, &bytes) {
        return Err(newer);
    }
    let session = Session::from_bundle(&bytes, None, &limits).map_err(|_| Unclaimed::NotAMap)?;
    let id = session.map().map(|m| m.meta().id).ok_or(Unclaimed::NotAMap)?;
    if may == May::Unchanged && known.is_some_and(|k| k.0 == id) {
        return Err(Unclaimed::NotAsKnown(digest));
    }
    Ok(There::Map(Seen { id, digest, older: raise.unasked(&bytes, digest)? }))
}

/// What is at `target`, and the first [`bundle::HEAD_BYTES`] of it, from one reading. What cannot be read is refused, never taken
/// for nothing.
fn seen(target: &ReplaceTarget) -> Result<(Found, Vec<u8>), IoRefusal> {
    let mut source = match target.dir.open_read(&target.name) {
        Ok(source) => source,
        Err(e) if e.kind() == RefusalKind::NotFound => return Ok((Found::Nothing, Vec::new())),
        Err(e) => return Err(e),
    };
    let most = usize::try_from(bundle::HEAD_BYTES).unwrap_or(usize::MAX);
    let (mut hash, mut start, mut chunk) = (blake3::Hasher::new(), Vec::new(), vec![0u8; 64 << 10]);
    loop {
        let n = source.read(&mut chunk)?;
        let read = chunk.get(..n).ok_or_else(|| IoRefusal::new(RefusalKind::Io, "a read reported more bytes than its buffer holds"))?;
        if read.is_empty() {
            return Ok((Found::File(hash.finalize()), start));
        }
        hash.update(read);
        start.extend_from_slice(read.get(..most.saturating_sub(start.len()).min(n)).unwrap_or_default());
    }
}

/// What is at `target`, for a picture or whatever else is no map being saved: refused where that is a map file, of whatever
/// version ([`Unclaimed::Taken`]), or cannot be read. The write goes over that and nothing else
/// ([`ReplaceTarget::write_durable_over_with`]), so a map that comes there while the picture is drawn stays.
pub fn no_map(target: &ReplaceTarget) -> Result<Found, Unclaimed> {
    let (found, start) = seen(target).map_err(Unclaimed::File)?;
    if bundle::is_map_file(&start) { Err(Unclaimed::Taken) } else { Ok(found) }
}

/// What is at `target`, for a caller told to write over any file there, map or not, and which asks nobody else for it: refused
/// all the same where only a later program can read it, or an older one can and `raise` would end that.
pub fn replaceable(target: &ReplaceTarget, raise: Raise<'_>) -> Result<Found, Unclaimed> {
    let (found, start) = seen(target).map_err(Unclaimed::File)?;
    let Found::File(digest) = found else { return Ok(found) };
    if let Some(newer) = newer(target, &start) {
        return Err(newer);
    }
    if bundle::format_of(&start).is_some() && raise.unasked(&start, digest)? {
        return Err(Unclaimed::Older(digest));
    }
    Ok(found)
}
