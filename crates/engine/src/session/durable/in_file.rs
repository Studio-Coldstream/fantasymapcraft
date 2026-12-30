//! A map kept in its recovery folder though all of it was saved: the host could not see at its close that the file still holds it
//! (a drive that is away). [`Session::close_keeping`] leaves a note beside the journal of which file that is and what was in it, so
//! that the folder can go once that file is seen again ([`Session::clear_left`], [`Session::attach`]), and until then the map
//! can be offered with the reason.
//!
//! **Bound to its journal.** The note holds only while the folder's `HEAD` is the very one it was written beside and the journal
//! ends where it ended then: a session that recovers the map publishes a new `HEAD`, and an edit goes past that end, so the
//! note never speaks for work the file does not have. One that cannot be read is no note: the map is offered as any other.

use fantasymapcraft_base::io::{DirCap, IoRefusal, Name, OwnedDir, write_durable};
use fantasymapcraft_base::{MapId, blake3};
use fantasymapcraft_format::Stamp;
use fantasymapcraft_journal as journal;
use serde_json::{Value, json};

use super::super::kept::Kept;
use super::save::remove_map;
use super::{Closed, DurableOptions, Recovery, Session, folder_error, journal_detail, take_lock};
use crate::error::ToolError;

/// The note's name in the recovery folder.
const NOTE_NAME: &str = "file.json";
const NOTE_VERSION: u64 = 1;
/// The most bytes of a note that are read: a path of [`PATH_MAX`](fantasymapcraft_base::io::PATH_MAX) bytes, each written as six.
const NOTE_MAX: usize = 32 * 1024;

/// A file of the user's that held a whole map, and what was in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InFile {
    /// Where it is, as the host names it.
    pub path: String,
    /// The BLAKE3 hash of its bytes.
    pub digest: [u8; 32],
}

/// The note of a recovery folder ([module](self)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftNote {
    pub file: InFile,
    /// The person was offered the map and left it: it is not offered again.
    pub declined: bool,
}

/// A note with what binds it to its journal.
struct Bound {
    note: LeftNote,
    map: MapId,
    head: [u8; 32],
    last: u64,
}

fn read_small(dir: &dyn DirCap, name: &str) -> Option<Vec<u8>> {
    let mut source = dir.open_read(&Name::new(name).ok()?).ok()?;
    let (mut bytes, mut chunk) = (Vec::new(), vec![0u8; 4096]);
    loop {
        let n = source.read(&mut chunk).ok()?;
        match chunk.get(..n)? {
            [] => return Some(bytes),
            read => bytes.extend_from_slice(read),
        }
        if bytes.len() > NOTE_MAX {
            return None;
        }
    }
}

fn head_hash(dir: &dyn DirCap) -> Option<[u8; 32]> {
    read_small(dir, "HEAD").map(|head| blake3::hash(&head))
}

impl Bound {
    /// The note of `dir`, if it has one that belongs to the `HEAD` there.
    fn read(dir: &dyn DirCap) -> Option<Bound> {
        let value: Value = serde_json::from_slice(&read_small(dir, NOTE_NAME)?).ok()?;
        let bytes = |key: &str| value[key].as_array()?.iter().map(|n| u8::try_from(n.as_u64()?).ok()).collect::<Option<Vec<u8>>>();
        let file = InFile { path: value["path"].as_str()?.to_owned(), digest: bytes("digest")?.try_into().ok()? };
        let note = LeftNote { file, declined: value["declined"].as_bool()? };
        let map = MapId::from_bytes(bytes("map")?.try_into().ok()?);
        let bound = Bound { note, map, head: bytes("head")?.try_into().ok()?, last: value["last"].as_u64()? };
        (value["version"].as_u64() == Some(NOTE_VERSION) && head_hash(dir) == Some(bound.head)).then_some(bound)
    }

    fn write(&self, dir: &dyn DirCap) -> Result<(), IoRefusal> {
        let value = json!({
            "version": NOTE_VERSION,
            "path": self.note.file.path,
            "digest": self.note.file.digest,
            "declined": self.note.declined,
            "map": self.map.as_bytes(),
            "head": self.head,
            "last": self.last,
        });
        write_durable(dir, &Name::new(NOTE_NAME)?, value.to_string().as_bytes()).map(drop)
    }
}

/// Clears `folder`, whose lock the caller holds, if all it keeps is what `digest`'s file holds: whether it did, `HEAD` gone. The
/// ledger of requests is kept as by any clean close.
pub(super) fn clear_held(folder: &OwnedDir, digest: &[u8; 32], options: &DurableOptions) -> Result<bool, ToolError> {
    let Some(bound) = Bound::read(folder.dir()).filter(|b| b.note.file.digest == *digest) else { return Ok(false) };
    let Some(opened) = journal::open(folder).map_err(|e| folder_error(journal_detail(&e)))? else { return Ok(false) };
    if !opened.is_intact() || opened.recovery.last().get() != bound.last || opened.books.inputs().unfinished().next().is_some() {
        return Ok(false);
    }
    let earlier = Kept::read(folder.dir()).ok().flatten();
    let kept = Kept::closing(bound.map, opened.books.ledger(), earlier.as_ref(), options.clock.unix_ms(), Vec::new());
    kept.write(folder.dir()).map_err(|e| folder_error(e.detail()))?;
    match remove_map(folder) {
        (Recovery::Kept, why) => Err(folder_error(why.unwrap_or_default())),
        _ => Ok(true),
    }
}

impl Session {
    /// Closes the map as [`Session::close_discard`] does, but leaves it in its recovery folder, with a note that `file` held all of
    /// it when it was last seen: for a host that cannot see at the close whether it still does. Refused, changing nothing, where
    /// that is refused. The note is left out where not every edit was saved, and where it cannot be written: the folder
    /// then keeps a map like any other.
    pub fn close_keeping(&mut self, file: &InFile, stamp: &Stamp) -> Result<Closed, ToolError> {
        self.check_settled()?;
        let saved = self.opened_saved.is_some_and(|s| s >= self.last_command);
        if let (Some(j), Some(map)) = (self.journal.0.as_ref(), &self.committed)
            && (saved || j.saved.is_some_and(|s| s >= self.last_command))
            && let Some(head) = head_hash(j.writer.dir().dir())
        {
            let note = LeftNote { file: file.clone(), declined: false };
            // Without it the map is offered as one that was not closed.
            let _ = Bound { note, map: map.meta().id, head, last: j.writer.durable().get() }.write(j.writer.dir().dir());
        }
        self.close(None, stamp)
    }

    /// The note of a recovery folder that [`Session::close_keeping`] left; none where that map was worked on since. It takes no lock
    /// and reads no map.
    pub fn left_note(folder: &OwnedDir) -> Option<LeftNote> {
        Bound::read(folder.dir()).map(|b| b.note)
    }

    /// Clears a recovery folder [`Session::close_keeping`] left, now that the file it names was seen to hold `digest`: whether it did.
    /// Not where its note says otherwise, or the map was worked on since. Refused while another session has the folder.
    pub fn clear_left(folder: &OwnedDir, digest: &[u8; 32], options: &DurableOptions) -> Result<bool, ToolError> {
        let _lock = take_lock(folder)?;
        clear_held(folder, digest, options)
    }

    /// Notes that the person was offered the map such a folder keeps and left it: it stays there, and is not offered again.
    pub fn decline_left(folder: &OwnedDir) -> Result<(), ToolError> {
        let _lock = take_lock(folder)?;
        let Some(mut bound) = Bound::read(folder.dir()) else { return Ok(()) };
        bound.note.declined = true;
        bound.write(folder.dir()).map_err(|e| folder_error(e.detail()))
    }
}
