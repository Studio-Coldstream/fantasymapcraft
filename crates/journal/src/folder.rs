//! The recovery folder as a whole: reading it back ([`open`]), publishing `HEAD`, and retiring
//! what the published `HEAD` no longer needs (§3.5 "One owner, one order", "Recovery").
//!
//! The folder holds `HEAD`, checkpoints `cp-<watermark>-<epoch>.fmc`, segments
//! `seg-<first>[-<n>].fmj`, the temporary files of atomic writes while one runs, and later the
//! owning process's advisory `lock` (which `platform` takes; this crate never touches it).

use std::collections::BTreeSet;

use fantasymapcraft_base::io::{EntryKind, Name, OwnedDir, RefusalKind, write_durable};

use crate::JournalError;
use crate::checkpoint::Checkpoint;
use crate::codec::read_bounded;
use crate::head::{Head, MAX_HEAD_BYTES, check_publishable, head_name, other_version};
use crate::ledger::{Books, Effect};
use crate::recover::{Recovery, Stop, recover};

/// A recovery folder read back (§3.5 "Recovery", steps 1 to 3): its `HEAD`, the checkpoint
/// `HEAD` names, the whole groups after the checkpoint's watermark, in order, and the journal's
/// books rebuilt from the checkpoint's and the replayed groups'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub head: Head,
    pub checkpoint: Checkpoint,
    pub recovery: Recovery,
    /// The invocation ledger and the sealed inputs as recovery read them: the checkpoint's, then
    /// every replayed group's ledger entry, seal, tombstone and commit. Its unfinished inputs are
    /// the ones to offer again ([`crate::Inputs::unfinished`]). What it says is durable once
    /// [`crate::Writer::start`] has returned on this folder: until then, records that an earlier
    /// process wrote but never synced may be read here and still vanish in a crash.
    pub books: Books,
    /// What [`open`] read, kept apart from the public fields: only `open` makes an `Opened`, and
    /// [`crate::Writer::start`] writes after one only if its fields are still what was read and the
    /// folder's `HEAD` is still that `HEAD` (issue #14).
    read: Read,
}

/// The `HEAD` [`open`] read, where its recovery ended, the `TxId` floor and a digest of the books:
/// everything [`crate::Writer::start`] copies, seals and continues by.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Read {
    head: Head,
    last: crate::Seq,
    stop: Stop,
    tx_floor: Option<crate::TxId>,
    books: [u8; 32],
}

impl Read {
    fn of(head: &Head, recovery: &Recovery, books: &Books) -> Read {
        let digest = fantasymapcraft_base::blake3::Hasher::new().update(&books.encode()).finalize();
        Read { head: head.clone(), last: recovery.last(), stop: recovery.stop.clone(), tx_floor: recovery.tx_floor(), books: digest }
    }
}

impl Opened {
    /// Whether recovery read everything `HEAD` lists, but for a torn tail of the active segment:
    /// what a crash leaves. Anything else (a gap, a short or missing segment, damage in a sealed
    /// one) is corruption, and [`crate::Writer::start`] refuses to write after it.
    pub fn is_intact(&self) -> bool {
        match &self.recovery.stop {
            Stop::End => true,
            Stop::Torn { segment, .. } => self.head.segments.last().is_some_and(|active| active.name == *segment),
            _ => false,
        }
    }

    /// `Ok` when this is what [`open`] read from `dir` and `dir` has not changed `HEAD` since: its
    /// `HEAD`, recovery and books are as read ([`JournalError::Unvalidated`] otherwise), and the
    /// folder's current `HEAD` is that `HEAD` ([`JournalError::Superseded`] for another epoch,
    /// [`JournalError::Unvalidated`] for another `HEAD` of the same epoch: another folder's).
    pub(crate) fn check_current(&self, dir: &OwnedDir) -> Result<(), JournalError> {
        let read = Read::of(&self.head, &self.recovery, &self.books);
        if read != self.read {
            return Err(JournalError::Unvalidated { why: "its HEAD, recovery or books were changed after the folder was read" });
        }
        match read_head(dir)? {
            Some(head) if head == self.head => Ok(()),
            Some(head) if head.epoch == self.head.epoch => Err(JournalError::Unvalidated { why: "the folder's HEAD is not the one that was read" }),
            found => Err(JournalError::Superseded { expected: self.head.epoch, found: found.map_or(0, |h| h.epoch) }),
        }
    }
}

/// Reads the recovery folder: `HEAD`, its checkpoint, and every whole group after the
/// checkpoint's watermark in the segments `HEAD` lists. `None` when the folder has no `HEAD`: no
/// map was ever published there, so nothing in it was acknowledged.
///
/// It only reads. A damaged `HEAD`, or a missing, damaged or mismatched checkpoint, is
/// [`JournalError::Damaged`]; a `HEAD` or a listed segment of another version of the format is
/// [`JournalError::OtherVersion`] (nothing is replayed from the folder); where replay stopped
/// otherwise is in the recovery ([`Opened::is_intact`]).
pub fn open(dir: &OwnedDir) -> Result<Option<Opened>, JournalError> {
    let Some(head) = read_head(dir)? else {
        return Ok(None);
    };
    let read = match dir.dir().open_read(&head.checkpoint) {
        Ok(mut source) => {
            Checkpoint::read(source.as_mut())?.ok_or_else(|| damaged(&head.checkpoint, "the checkpoint is torn, corrupt or over the size limit"))?
        }
        Err(e) if e.kind() == RefusalKind::NotFound => return Err(damaged(&head.checkpoint, "the checkpoint HEAD names is missing")),
        Err(e) => return Err(e.into()),
    };
    let checkpoint = read.checkpoint;
    if checkpoint.at.seq != head.watermark {
        return Err(damaged(&head.checkpoint, "the checkpoint's watermark is not the one HEAD gives"));
    }
    let mut books =
        Books::decode(&read.books, head.watermark).ok_or_else(|| damaged(&head.checkpoint, "the checkpoint's books are of another version or malformed"))?;
    let recovery = recover(dir, &head.segments, head.replay_from())?;
    if let Stop::OtherVersion { segment, magic } = &recovery.stop {
        return Err(JournalError::OtherVersion { file: segment.clone(), magic: *magic });
    }
    for group in &recovery.groups {
        // Recovery returns only groups whose books' records it checked, so this never fails.
        let effect = Effect::of(group).map_err(|_| JournalError::Unrecoverable(recovery.stop.clone()))?;
        books.apply(group.span(), &effect);
    }
    let read = Read::of(&head, &recovery, &books);
    Ok(Some(Opened { head, checkpoint, recovery, books, read }))
}

fn damaged(file: &Name, why: &'static str) -> JournalError {
    JournalError::Damaged { file: file.clone(), why }
}

/// The current `HEAD`, or `None` if there is none. A `HEAD` of another version of the format is
/// [`JournalError::OtherVersion`].
pub(crate) fn read_head(dir: &OwnedDir) -> Result<Option<Head>, JournalError> {
    let name = head_name()?;
    let mut source = match dir.dir().open_read(&name) {
        Ok(source) => source,
        Err(e) if e.kind() == RefusalKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let bytes = read_bounded(source.as_mut(), MAX_HEAD_BYTES)?.ok_or_else(|| damaged(&name, "HEAD is over the size limit"))?;
    if let Some(magic) = other_version(&bytes) {
        return Err(JournalError::OtherVersion { file: name, magic });
    }
    Head::decode(&bytes).map(Some).ok_or_else(|| damaged(&name, "HEAD is torn or corrupt"))
}

/// Why a publication did not certainly take effect.
pub(crate) enum Unpublished {
    /// `HEAD` is as it was.
    No(JournalError),
    /// The new `HEAD` replaced the old one, but the folder sync failed: after a crash either may be
    /// the durable one.
    Maybe(JournalError),
}

/// Publishes `head`, if the current `HEAD` is still the one of epoch `expected` (0: there is none):
/// the **commit point** of every procedure (§3.5). Another epoch means another writer published
/// since, and nothing is written.
pub(crate) fn publish(dir: &OwnedDir, expected: u64, head: &Head) -> Result<(), Unpublished> {
    check_publishable(head).map_err(|e| Unpublished::No(e.into()))?;
    check_epoch(dir, expected).map_err(Unpublished::No)?;
    let name = head_name().map_err(|e| Unpublished::No(e.into()))?;
    match write_durable(dir.dir(), &name, &head.encode()) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == RefusalKind::DurabilityUnknown => Err(Unpublished::Maybe(e.into())),
        Err(e) => Err(Unpublished::No(e.into())),
    }
}

/// Fails with [`JournalError::Superseded`] unless the current `HEAD` has epoch `expected` (0: there
/// is none).
pub(crate) fn check_epoch(dir: &OwnedDir, expected: u64) -> Result<(), JournalError> {
    let found = read_head(dir)?.map_or(0, |h| h.epoch);
    if found == expected { Ok(()) } else { Err(JournalError::Superseded { expected, found }) }
}

/// Whether `name` is one of the journal's checkpoints or segments.
fn is_journal_file(name: &Name) -> bool {
    let s = name.as_str();
    (s.starts_with("seg-") && s.ends_with(".fmj")) || (s.starts_with("cp-") && s.ends_with(".fmc"))
}

/// Retires what `head`, **already durable**, does not name (§3.5 fencing rule 3): sealed
/// segments and checkpoints it dropped, leftovers of a crash (segments and checkpoints no `HEAD`
/// ever named, spare segment names) and the temporary files of interrupted atomic writes; then
/// syncs the folder. Other files (the lock) are left alone.
///
/// Call it only right after `head` was published with `Ok`, on the writer, so no atomic write is
/// running. Nothing it removes is needed by `head`, so a failure, or a crash that keeps any subset
/// of its removals, costs nothing: what is left is retired after the next publication.
pub(crate) fn retire(dir: &OwnedDir, head: &Head) -> Result<(), JournalError> {
    let keep: BTreeSet<&Name> = head.segments.iter().map(|s| &s.name).chain([&head.checkpoint]).collect();
    for entry in dir.dir().list()? {
        if entry.kind == EntryKind::File && is_journal_file(&entry.name) && !keep.contains(&entry.name) {
            match dir.dir().remove(&entry.name) {
                Ok(()) => {}
                Err(e) if e.kind() == RefusalKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    dir.sweep_temporaries()?;
    dir.dir().sync()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::io::DirCap;
    use fantasymapcraft_testkit::memfs::MemFs;

    use super::*;
    use crate::codec::Encoder;
    use crate::record::session_payload;
    use crate::record::tests::frame_with_magic;
    use crate::{Group, Kind, Position, Seq, Writer};

    /// Every file of folder `r` with its bytes, by name.
    fn files(fs: &MemFs) -> Vec<(Name, Vec<u8>)> {
        let dir = fs.dir("r");
        let mut out: Vec<(Name, Vec<u8>)> = dir
            .list()
            .unwrap()
            .into_iter()
            .map(|entry| {
                let mut bytes = Vec::new();
                dir.open_read(&entry.name).unwrap().read_to_end(&mut bytes).unwrap();
                (entry.name, bytes)
            })
            .collect();
        out.sort();
        out
    }

    /// A `HEAD` of another version of the folder's format, the one before commit marks (`FMH1`,
    /// whose segments are `FMJ1`) or a later one, is refused with a typed error naming it, by
    /// [`open`] and by [`Writer::create`], and the folder is left byte for byte as it was.
    #[test]
    fn a_head_of_another_version_is_refused_and_kept() {
        for magic in [*b"FMH1", *b"FMH3"] {
            let fs = MemFs::new();
            let mut writer = Writer::create(OwnedDir::new(Box::new(fs.dir("r"))), b"", Position::ORIGIN).unwrap();
            writer.submit(Group::new(None).record(Kind::app(Kind::FIRST_APP).unwrap(), b"a".to_vec())).unwrap();
            writer.commit().unwrap();
            let head = writer.head();
            drop(writer);
            // The same HEAD as that version writes it: this layout, with its magic.
            let current = head.encode();
            let mut out = Encoder::new(magic);
            out.bytes(&current[4..current.len() - 4]);
            fs.plant("r", &head_name().unwrap(), &out.finish());
            let before = files(&fs);
            let refused = Err(JournalError::OtherVersion { file: head_name().unwrap(), magic });
            assert_eq!(open(&OwnedDir::new(Box::new(fs.dir("r")))), refused, "{}: open", magic.escape_ascii());
            let created = Writer::create(OwnedDir::new(Box::new(fs.dir("r"))), b"", Position::ORIGIN).map(drop);
            assert_eq!(created, refused.map(drop), "{}: create", magic.escape_ascii());
            assert_eq!(files(&fs), before, "{}: the folder is unchanged", magic.escape_ascii());
        }
    }

    /// A listed segment of another version of the record format, the one before commit marks
    /// (`FMJ1`) or a later one, is refused with a typed error naming it, and the folder is left
    /// byte for byte as it was: nothing is replayed from it, and a torn tail is not assumed, so
    /// no start can drop the segment.
    #[test]
    fn a_segment_of_another_version_is_refused_and_kept() {
        for magic in [*b"FMJ1", *b"FMJ3"] {
            let fs = MemFs::new();
            let app = Kind::app(Kind::FIRST_APP).unwrap();
            let mut writer = Writer::create(OwnedDir::new(Box::new(fs.dir("r"))), b"", Position::ORIGIN).unwrap();
            writer.submit(Group::new(None).record(app, b"a".to_vec())).unwrap();
            writer.commit().unwrap();
            let active = writer.segment();
            drop(writer);
            // The same group as that version writes it: no commit mark before it.
            let first = active.first.get();
            let old = [
                frame_with_magic(magic, Kind::SESSION.get(), first, 0, 0, 1, &session_payload(Seq::new(first), None)),
                frame_with_magic(magic, app.get(), first + 1, 0, 0, 1, b"a"),
            ]
            .concat();
            fs.plant("r", &active.name, &old);
            let before = files(&fs);
            let refused = open(&OwnedDir::new(Box::new(fs.dir("r"))));
            assert_eq!(refused, Err(JournalError::OtherVersion { file: active.name.clone(), magic }), "{}", magic.escape_ascii());
            assert_eq!(files(&fs), before, "{}: the folder is unchanged", magic.escape_ascii());
        }
    }
}
