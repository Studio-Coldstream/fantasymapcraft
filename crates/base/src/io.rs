//! File capabilities: the only way a crate below `platform` touches files (architecture §4.2).
//!
//! A [`DirCap`] is a directory its holder may use, and nothing outside it: every operation takes a
//! [`Name`], a single path component, so no request can climb out of the directory. Opened files are
//! [`Source`]s (read) and [`Sink`]s (write, append, sync). A [`ReplaceTarget`] is the destination of an
//! atomic save: a directory and a final name.
//!
//! Durability is explicit, as in the crash protocol (§3.5): data written to a [`Sink`] is durable
//! only after [`Sink::sync_data`] or [`Sink::sync_all`], and a created, renamed or removed name only
//! after [`DirCap::sync`] of its directory. [`write_durable`] composes them into the one atomic write:
//! after a crash the file holds its old or its new content, never a mix. [`write_durable_over`] is the same over a file that
//! others may write too: it replaces only what the caller has looked at.
//!
//! **Temporary files are reserved.** Names ending in [`TEMP_SUFFIX`] belong to atomic writes: a
//! [`DirCap`] refuses to create, append to or rename onto them, and only [`write_durable`] makes them
//! (through [`DirCap::create_temporary`] and a [`TempName`] no other code can build). So in a folder
//! nothing but our capabilities writes to, every such file is a leftover of an interrupted atomic
//! write. Only such a folder, an [`OwnedDir`] (the app-private recovery folder), can be swept of
//! them; a user's folder, reached through a [`ReplaceTarget`], never is.
//!
//! **Advisory locks.** [`DirCap::try_lock`] takes a named advisory lock in the directory for as long
//! as its [`LockGuard`] lives: the recovery folder's `lock`, so one process at a time edits a map
//! (§3.5 "Other journals", §6.3). A directory that cannot hold locks refuses, never pretends.
//!
//! **Authorities.** An [`Authority`] turns a path a caller names (a [`PathRequest`]) into an opened
//! [`Source`] or a [`ReplaceTarget`], or refuses: the user's (paths from the command line or a
//! dialog), or one confined to the automation roots (rule 18: an agent's file access). Each says
//! what it is ([`AuthorityKind`]). App-private storage (the recovery folder) is never reached by a
//! path: its folders are [`OwnedDir`]s handed out by `platform`, and no request names them.
//!
//! `platform` implements these over the operating system; `testkit` implements them in memory,
//! with crash and fault injection, for the durability tests.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::blake3;

/// Why a file operation did not happen: refused by the capability, or failed in the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoRefusal {
    kind: RefusalKind,
    detail: String,
    /// Boxed, so that a refusal stays small.
    doubt: Option<Box<Doubt>>,
}

/// The class of an [`IoRefusal`], for callers that react differently (an absent file is often fine).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefusalKind {
    /// The name is not a single, portable path component (see [`Name::new`]).
    InvalidName,
    /// No file or directory has that name.
    NotFound,
    /// The name exists and the operation needs it not to.
    AlreadyExists,
    /// The system or the capability does not allow it.
    Denied,
    /// The disk or the quota is full.
    StorageFull,
    /// Any other failure of the system: an I/O error, a failed sync, a lost device.
    Io,
    /// The change took effect (a file was replaced and readers see the new content), but the sync
    /// that makes it durable failed: after a crash it may be undone.
    DurabilityUnknown,
    /// An advisory lock is held by another holder ([`DirCap::try_lock`]).
    Locked,
    /// A file is not what the caller looked at any more ([`write_durable_over`]): it was left as it is.
    Changed,
    /// Nor is it, but it cannot be said that it was left as it was: what is where instead is told ([`IoRefusal::doubt`]).
    InDoubt,
}

/// What is where after [`write_durable_over`] could not leave a file as it was. Nothing is lost: what is not under the file's
/// name is `kept`, beside it. `sure` is whether the folder confirmed that this survives a crash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// The new file is under the name, and what was there could not be put back.
    NotPutBack { kept: Name, sure: bool },
    /// What was there is back, but the folder did not confirm it: after a crash the new file may be under the name, and what was
    /// there `kept`. Until then that is the new file, or none.
    PutBackUnsure { kept: Name },
    /// Others wrote to the file at the same moment: a file of theirs is under the name, and another that was there `kept`.
    Others { kept: Name, sure: bool },
    /// No file is under the name: what was there was taken aside and could not be given its name back. The new file was not saved.
    Nothing { kept: Name, sure: bool },
    /// One of the two files could not be read again, so whose is under the name, and whose `kept`, is not known.
    Unknown { kept: Name, sure: bool },
}

impl IoRefusal {
    pub fn new(kind: RefusalKind, detail: impl Into<String>) -> Self {
        Self { kind, detail: detail.into(), doubt: None }
    }

    /// A refusal that says what is where now ([`RefusalKind::InDoubt`]), for the reason `why`.
    fn in_doubt(name: &Name, doubt: Doubt, why: &IoRefusal) -> Self {
        let now = match &doubt {
            Doubt::NotPutBack { kept, .. } => format!("the new file is there, and what was there is kept beside it as {kept}"),
            Doubt::PutBackUnsure { kept } => {
                format!("what was there was put back, but that may not survive a crash: then it is beside it as {kept}")
            }
            Doubt::Others { kept, .. } => format!("others wrote to it at the same moment: a file of theirs is there, and another is kept beside it as {kept}"),
            Doubt::Nothing { kept, .. } => format!("no file is there now: what was there is beside it as {kept}"),
            Doubt::Unknown { kept, .. } => format!("a file could not be read again, so it is not known which is there and which is kept beside it as {kept}"),
        };
        Self { kind: RefusalKind::InDoubt, detail: format!("{name}: {}; {now}", why.detail), doubt: Some(Box::new(doubt)) }
    }

    /// What is where, of a [`RefusalKind::InDoubt`].
    pub fn doubt(&self) -> Option<&Doubt> {
        self.doubt.as_deref()
    }

    pub fn kind(&self) -> RefusalKind {
        self.kind
    }

    /// What happened, in English, with the name or path involved.
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

/// What happened, in a sentence keyed by its kind (translated), with the detail as a literal (the
/// system's own words and the name involved, never translated). `Display` stays the detail, for
/// logs (#540).
impl crate::Explain for IoRefusal {
    fn message(&self) -> crate::Message {
        if let Some(doubt) = self.doubt() {
            return doubt.message();
        }
        let key = match self.kind {
            RefusalKind::InvalidName => "That file name cannot be used on every system: {detail}",
            RefusalKind::NotFound => "Nothing with that name was found: {detail}",
            RefusalKind::AlreadyExists => "That name already exists: {detail}",
            RefusalKind::Denied => "This file operation is not allowed: {detail}",
            RefusalKind::StorageFull => "The disk or storage quota is full: {detail}",
            RefusalKind::Io => "The file operation failed: {detail}",
            RefusalKind::DurabilityUnknown => "The change was made, but it may not survive a crash: {detail}",
            RefusalKind::Locked => "The file is already locked: {detail}",
            RefusalKind::Changed => "The file was changed meanwhile, so it was left as it is: {detail}",
            RefusalKind::InDoubt => "What is in the file now could not be settled: {detail}",
        };
        crate::Message::new(key).with("detail", crate::Arg::Literal(self.detail.clone()))
    }
}

impl crate::Explain for Doubt {
    fn message(&self) -> crate::Message {
        let (key, kept) = match self {
            Doubt::NotPutBack { kept, sure: true } => (
                "What was there is not the file that was looked at, and it could not be put back. The new file is in its place now, and what was there is kept beside it as {kept}.",
                kept,
            ),
            Doubt::NotPutBack { kept, sure: false } => (
                "What was there is not the file that was looked at, and it could not be put back. The new file is in its place now, and what was there is beside it as {kept}. The disk did not confirm this, so look at both after a crash.",
                kept,
            ),
            Doubt::PutBackUnsure { kept } => (
                "The new file was not saved, and what was there was put back, but the disk did not confirm that. After a crash it may be beside it as {kept}, with the new file or none in its place.",
                kept,
            ),
            Doubt::Others { kept, sure: true } => (
                "Other programs changed the file while it was being saved. One of their files is in its place now, and another that was there is kept beside it as {kept}. The new file was not saved.",
                kept,
            ),
            Doubt::Others { kept, sure: false } => (
                "Other programs changed the file while it was being saved. One of their files is in its place now, and another that was there is beside it as {kept}. The disk did not confirm this, so look at both after a crash. The new file was not saved.",
                kept,
            ),
            Doubt::Nothing { kept, sure: true } => (
                "The new file was not saved, and what was there could not be given its name back: it is kept beside it as {kept}, and no file has the name now. Rename it to have it back.",
                kept,
            ),
            Doubt::Nothing { kept, sure: false } => (
                "The new file was not saved, and what was there could not be given its name back: it is beside it as {kept}, and no file has the name now. The disk did not confirm this, so look again after a crash.",
                kept,
            ),
            Doubt::Unknown { kept, sure: true } => (
                "A file could not be read again while it was being saved, so it is not known whether the new file or what was there is in its place now. The other one is kept beside it as {kept}. Look at both.",
                kept,
            ),
            Doubt::Unknown { kept, sure: false } => (
                "A file could not be read again while it was being saved, so it is not known whether the new file or what was there is in its place now. The other one is beside it as {kept}. The disk did not confirm this, so look at both, and again after a crash.",
                kept,
            ),
        };
        crate::Message::new(key).with("kept", crate::Arg::Literal(kept.to_string()))
    }
}

impl fmt::Display for IoRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for IoRefusal {}

/// The longest name, in bytes: the common limit of the file systems we write to.
pub const NAME_MAX: usize = 255;

/// A single path component, valid as a file name on every system we ship to.
///
/// It has no separator, is not `.` or `..`, and avoids what Windows refuses or silently changes
/// (reserved characters, a trailing dot or space, device names such as `NUL`), so a name accepted
/// here means the same file on Linux, macOS and Windows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(String);

impl Name {
    pub fn new(name: &str) -> Result<Self, IoRefusal> {
        let refuse = |why: &str| Err(IoRefusal::new(RefusalKind::InvalidName, format!("invalid file name {name:?}: {why}")));
        if name.is_empty() {
            return refuse("empty");
        }
        if name.len() > NAME_MAX {
            return refuse("longer than 255 bytes");
        }
        if name == "." || name == ".." {
            return refuse("a relative directory reference");
        }
        if let Some(c) = name.chars().find(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')) {
            return refuse(&format!("contains {c:?}"));
        }
        if name.ends_with('.') || name.ends_with(' ') {
            return refuse("ends with a dot or a space");
        }
        if is_windows_device(name) {
            return refuse("a reserved device name");
        }
        Ok(Self(name.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// This name with `suffix` appended, checked as a new name.
    pub fn with_suffix(&self, suffix: &str) -> Result<Self, IoRefusal> {
        Self::new(&format!("{}{suffix}", self.0))
    }

    /// Whether the name is reserved for the temporary files of atomic writes (it ends in
    /// [`TEMP_SUFFIX`]).
    pub fn is_reserved(&self) -> bool {
        self.0.ends_with(TEMP_SUFFIX)
    }

    /// Refuses a reserved name ([`RefusalKind::Denied`]): every [`DirCap`] implementation calls this
    /// before it creates, appends to or renames onto `self`.
    pub fn ensure_unreserved(&self) -> Result<(), IoRefusal> {
        if self.is_reserved() {
            return Err(IoRefusal::new(RefusalKind::Denied, format!("{self}: names ending in {TEMP_SUFFIX} are reserved for temporary files")));
        }
        Ok(())
    }
}

/// The name of an atomic write's temporary file. Only [`write_durable`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TempName(Name);

impl TempName {
    pub fn as_name(&self) -> &Name {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9` and `LPT0`–`LPT9`, in any case, alone or before an
/// extension: Windows opens the device instead of a file.
fn is_windows_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ').to_ascii_uppercase();
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" => true,
        s => {
            let digit = s.strip_prefix("COM").or_else(|| s.strip_prefix("LPT"));
            digit.is_some_and(|d| matches!(d, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
        }
    }
}

/// What a directory entry is. Symbolic links and other special files are [`EntryKind::Other`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    Other,
}

/// One entry of [`DirCap::list`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: Name,
    pub kind: EntryKind,
}

/// A file opened for reading, from its start.
pub trait Source: Send {
    /// Reads up to `buf.len()` bytes; `Ok(0)` at the end of the file.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal>;

    /// The file's length in bytes, as it stands now. An authority that cannot tell refuses
    /// ([`RefusalKind::Denied`], the default): the caller then knows nothing about the length
    /// and admits the most its own limits allow.
    fn file_len(&self) -> Result<u64, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, "this file cannot tell its length"))
    }

    /// Reads to the end of the file, appending to `out`; returns the number of bytes read.
    fn read_to_end(&mut self, out: &mut Vec<u8>) -> Result<usize, IoRefusal> {
        let mut chunk = vec![0u8; 64 * 1024];
        let mut total = 0;
        loop {
            let n = self.read(&mut chunk)?;
            let Some(read) = chunk.get(..n) else {
                return Err(IoRefusal::new(RefusalKind::Io, "a read reported more bytes than its buffer holds"));
            };
            if read.is_empty() {
                return Ok(total);
            }
            out.extend_from_slice(read);
            total += n;
        }
    }
}

/// A file opened for writing at its end: a new file from [`DirCap::create_new`], or an existing one
/// from [`DirCap::open_append`]. `Sync` too (every method takes `&mut self`), so whatever holds an
/// open file, such as the journal's writer in an engine session, can be shared to be read.
pub trait Sink: Send + Sync {
    /// Writes every byte, or fails. Written bytes are visible to readers at once and durable only
    /// after a sync; after a failure, any prefix of `bytes` may have been written.
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal>;

    /// Makes the written data durable (and the metadata needed to read it back, such as the size).
    fn sync_data(&mut self) -> Result<(), IoRefusal>;

    /// Makes the written data and all of the file's metadata durable. The file's name in its
    /// directory is durable only after [`DirCap::sync`].
    fn sync_all(&mut self) -> Result<(), IoRefusal>;
}

/// A directory the holder may use, and nothing outside it (architecture §4.2).
///
/// Changes to the directory's names (create, replace, remove) are durable only after [`DirCap::sync`]
/// returns `Ok`. After a failed sync, the changes it covered may never become durable, even if a
/// later sync succeeds: the caller must not assume a retry makes them so (§3.5 fences a segment on
/// its first failure). An implementation that cannot make names durable returns an error from
/// `sync`; it never returns `Ok` without the guarantee.
pub trait DirCap: Send + Sync {
    /// The entries of this directory, in no particular order. Entries whose names are not valid
    /// [`Name`]s are left out: no operation could name them ([`DirCap::unlisted`]).
    fn list(&self) -> Result<Vec<Entry>, IoRefusal>;
    /// What [`DirCap::list`] leaves out for its name, as a person may read it: for one who must not lose a file unsaid.
    fn unlisted(&self) -> Result<Vec<String>, IoRefusal> {
        Ok(Vec::new())
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal>;

    /// Creates an empty file; fails with [`RefusalKind::AlreadyExists`] if the name exists, and with
    /// [`RefusalKind::Denied`] if it is reserved for temporary files ([`Name::ensure_unreserved`]).
    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal>;

    /// Creates the temporary file of an atomic write, as [`DirCap::create_new`] does but under a
    /// reserved name, and for its owner alone where files say who may read them ([`DirCap::admit`]).
    /// Only [`write_durable`] can make a [`TempName`].
    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal>;

    /// Lets those at the finished `temp` who may read and write it once it is `name`: whom the file of that name lets now, or,
    /// where there is none, whom a new file lets. Called before `temp` is synced and takes the name. Where that cannot be given whole
    /// it stays with the owner alone, which the answer says. Nothing to do where files do not say who may read them. It has no default, as a folder that hands its work to
    /// another has to hand this on too: its files would all be closed.
    fn admit(&self, temp: &TempName, name: &Name) -> Access;

    /// Opens an existing file for writing at its end; fails with [`RefusalKind::NotFound`] if absent,
    /// and with [`RefusalKind::Denied`] if the name is reserved for temporary files.
    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal>;

    /// Renames `temp` to `name` within this directory, atomically replacing any file called `name`:
    /// readers see the old file or the new one, never neither. It returns `Ok` exactly when the
    /// rename took effect; it is durable only after [`DirCap::sync`]. Fails with
    /// [`RefusalKind::Denied`] if `name` is reserved for temporary files.
    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal>;

    /// Gives `temp` the name `name` only if no file has it, in one step: `Ok(true)`. Fails with
    /// [`RefusalKind::AlreadyExists`] if one has, whenever it got there. `Ok(false)`, nothing done, where this folder has no
    /// such step (the default). As [`DirCap::replace`] in all else; a crash may leave `temp` beside `name`, the same file.
    fn publish_new(&self, _temp: &Name, _name: &Name) -> Result<bool, IoRefusal> {
        Ok(false)
    }

    /// Renames `from` to `to` only if no file has that name, all in one step, so what `from` was at that moment is what `to` is, and
    /// nothing else is touched: `Ok(true)`. Not by a second name and a removal, as [`DirCap::publish_new`] may: that is for a
    /// `temp` of the caller's own. `Ok(false)`, nothing done, where this folder has no such step (the default).
    fn move_new(&self, _from: &Name, _to: &Name) -> Result<bool, IoRefusal> {
        Ok(false)
    }

    /// Swaps the files called `temp` and `name` in one step: `Ok(true)`, so what `name` was can be looked at once it is out of
    /// everybody's way, and put back. `Ok(false)`, nothing done, where this folder has no such step (the default). Fails with
    /// [`RefusalKind::NotFound`] when `name` has no file. As [`DirCap::replace`] in all else.
    fn exchange(&self, _temp: &Name, _name: &Name) -> Result<bool, IoRefusal> {
        Ok(false)
    }

    /// Takes whatever file is called `name` at that moment aside, to `aside`, which no file has, in one step: `Ok(true)`, so what it was
    /// can be looked at out of everybody's way, and is never written over. `Ok(false)`, nothing done, where this folder has no such
    /// step (the default), or none that gives a file a name only while that is free ([`DirCap::publish_new`]): then it could not be
    /// given its name back safely. Fails with [`RefusalKind::NotFound`] when `name` has no file, and with
    /// [`RefusalKind::AlreadyExists`] when `aside` has one.
    fn take_aside(&self, _name: &Name, _aside: &Name) -> Result<bool, IoRefusal> {
        Ok(false)
    }

    /// Which file `name` is, with its length and when it was last written: while that is the same, the name was not given to
    /// another file and, as far as its system tells, the file not written to. `None` where this folder cannot tell (the
    /// default).
    fn mark(&self, _name: &Name) -> Result<Option<(FileId, FileStamp)>, IoRefusal> {
        Ok(None)
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal>;

    /// The durability barrier for names: every create, replace and remove in this directory before
    /// this call is durable when it returns `Ok`.
    fn sync(&self) -> Result<(), IoRefusal>;

    /// Takes the advisory lock `name` in this directory without waiting, held until the returned
    /// guard is dropped (or its process ends). Fails with [`RefusalKind::Locked`] while another
    /// holder, in this process or another, has it. The lock may be kept in a file called `name`,
    /// which the holder leaves alone. A directory that cannot hold locks refuses with
    /// [`RefusalKind::Denied`]: that is the default, so no implementation claims a lock it does
    /// not hold.
    fn try_lock(&self, name: &Name) -> Result<Box<dyn LockGuard>, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, format!("lock {name}: this folder cannot hold locks")))
    }
}

/// A held advisory lock ([`DirCap::try_lock`]): dropping it releases the lock.
pub trait LockGuard: Send + Sync {}

/// The destination of an atomic write (a save or an export): its directory and its final name.
pub struct ReplaceTarget {
    pub dir: Box<dyn DirCap>,
    pub name: Name,
}

impl ReplaceTarget {
    /// [`write_durable`] into this target.
    pub fn write_durable(&self, bytes: &[u8]) -> Result<Access, IoRefusal> {
        write_durable(self.dir.as_ref(), &self.name, bytes)
    }

    /// [`write_durable_over`] into this target.
    pub fn write_durable_over(&self, found: Found, bytes: &[u8]) -> Result<Access, IoRefusal> {
        write_durable_over(self.dir.as_ref(), &self.name, found, bytes)
    }

    /// [`write_durable_over_with`] into this target.
    pub fn write_durable_over_with<E: From<IoRefusal>>(&self, found: Found, write: impl FnOnce(&mut dyn Sink) -> Result<(), E>) -> Result<Access, E> {
        write_durable_over_with(self.dir.as_ref(), &self.name, found, write)
    }

    /// What is there now, for [`ReplaceTarget::write_durable_over`]: the whole file is read.
    pub fn find(&self) -> Result<Found, IoRefusal> {
        match digest_at(self.dir.as_ref(), &self.name) {
            Ok(digest) => Ok(Found::File(digest)),
            Err(e) if e.kind() == RefusalKind::NotFound => Ok(Found::Nothing),
            Err(e) => Err(e),
        }
    }

    /// [`write_durable_with`] into this target.
    pub fn write_durable_with<E: From<IoRefusal>>(&self, write: impl FnOnce(&mut dyn Sink) -> Result<(), E>) -> Result<Access, E> {
        write_durable_with(self.dir.as_ref(), &self.name, write)
    }
}

/// The longest path a [`PathRequest`] may name, in bytes.
pub const PATH_MAX: usize = 4096;

/// A path a caller names, as it gave it: checked only for what no authority could accept (empty,
/// a NUL, longer than [`PATH_MAX`]); what it resolves to is the [`Authority`]'s to decide, at open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathRequest(String);

impl PathRequest {
    pub fn new(path: &str) -> Result<Self, IoRefusal> {
        let refuse = |why: &str| Err(IoRefusal::new(RefusalKind::InvalidName, format!("invalid path: {why}")));
        if path.trim().is_empty() {
            return refuse("empty");
        }
        if path.len() > PATH_MAX {
            return refuse("longer than 4096 bytes");
        }
        if path.contains('\0') {
            return refuse("contains a NUL character");
        }
        Ok(Self(path.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PathRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an [`Authority`] grants (architecture §4.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthorityKind {
    /// The user's: any path the user named (on the command line, in a dialog).
    User,
    /// An agent's: only files beneath these roots, resolved (symbolic links followed) and compared
    /// at open time. Write roots are readable too.
    Confined { read_roots: Vec<String>, write_roots: Vec<String> },
    /// The app's own storage (the recovery folder): reached by no path any caller names.
    AppPrivate,
}

/// The only way a crate opens a file a caller names (architecture §4.2). Each operation resolves
/// and checks the request when it opens, and hands back an opened handle, so what was checked is
/// what is used. Refusals say what was refused and why ([`IoRefusal`]).
///
/// §4.2's `create`, `dir` and `resolve_linked` arrive with their first callers (saving a copy,
/// linked assets, user packs).
pub trait Authority: Send + Sync {
    /// What this authority grants.
    fn describe(&self) -> AuthorityKind;

    /// Opens an existing regular file for reading.
    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal>;

    /// The destination of an atomic write of the file `req`: its folder, opened, and its name. The
    /// folder must exist; the file need not.
    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal>;

    /// Which existing file `req` names, as its system knows it ([`FileId`]): two requests name the
    /// same file exactly when their ids are equal, whatever their spelling (a symbolic link, another
    /// letter case on a system that ignores case). Refused when there is no such file, and by an
    /// authority that cannot tell ([`RefusalKind::Denied`], the default): the caller then knows
    /// nothing about the file's identity.
    fn identify(&self, req: &PathRequest) -> Result<FileId, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, format!("identify {req}: this authority cannot tell which file a path names")))
    }

    /// The length of the file `req` names and when it was last written, without reading it: the same twice, it need not be
    /// read again to know that it is as it was. Refused by an authority that cannot tell ([`RefusalKind::Denied`], the default).
    fn stat(&self, req: &PathRequest) -> Result<FileStamp, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, format!("stat {req}: this authority cannot tell when a file was written")))
    }
}

/// A file's length in bytes and the time it was last written, in the system's own count ([`Authority::stat`]): only ever
/// compared with an earlier one of the same file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub written: i128,
}

/// A file's identity as its system knows it ([`Authority::identify`]): its volume and its number
/// on that volume (device and inode on Unix, volume serial number and file index on Windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileId {
    volume: i128,
    file: u128,
}

impl FileId {
    pub fn new(volume: i128, file: u128) -> Self {
        Self { volume, file }
    }
}

/// The suffix of the temporary siblings [`write_durable`] writes first: `<name>.<n>.fmc-tmp`.
pub const TEMP_SUFFIX: &str = ".fmc-tmp";

/// How many temporary names [`write_durable`] tries before giving up, when others already exist.
const TEMP_ATTEMPTS: u32 = 64;

/// Numbers temporary files, so concurrent calls in this process never pick the same name; a name
/// taken by another process (or left by a crash) is skipped because it is created exclusively.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Replaces `name` in `dir` with `bytes` so that, after a crash at any point, the file holds its old
/// content or `bytes`, never a mix (§3.5 "Durable primitives").
///
/// The file keeps who may read and write it, and is at no moment open to others ([`DirCap::admit`]).
///
/// Creates a temporary sibling `<name>.<n>.fmc-tmp` of its own (exclusively, so no other call uses
/// it), writes and syncs it, renames it over `name` (the replace) and syncs the directory (the
/// durability barrier). Overlapping calls for the same `name` are safe: each publishes only its own
/// complete, synced file, and the last rename wins.
///
/// - `Ok`: the new content is in place and durable.
/// - [`RefusalKind::DurabilityUnknown`]: the replace happened, so readers see the new content, but
///   the directory sync failed, so after a crash `name` may hold the old content or the new.
/// - Any other error: `name` is untouched and this call's temporary file is removed if possible.
///
/// A temporary file is left behind only when the system fails during the call (a crash, or a failed
/// removal); this function never removes one it did not create. In an [`OwnedDir`], leftovers are
/// removed by [`OwnedDir::sweep_temporaries`]; in a user's folder they stay (a crash's leftover there
/// is the user's to delete, never ours to guess).
pub fn write_durable(dir: &dyn DirCap, name: &Name, bytes: &[u8]) -> Result<Access, IoRefusal> {
    write_durable_with(dir, name, |sink| sink.write_all(bytes))
}

/// [`write_durable`] with the content streamed by `write` into the temporary file, for output too
/// large to hold at once (a banded PNG export). `write` returns its own error type, so a failure of
/// the encoder is reported as itself; whatever `write` returns, an error leaves `name` untouched and
/// this call's temporary file removed if possible. Never a partial file under `name`.
pub fn write_durable_with<E: From<IoRefusal>>(dir: &dyn DirCap, name: &Name, write: impl FnOnce(&mut dyn Sink) -> Result<(), E>) -> Result<Access, E> {
    let (temp, mut sink) = create_temporary(dir, name)?;
    let written = write(sink.as_mut()).and_then(|()| {
        let access = dir.admit(&temp, name);
        sink.sync_all().map(|()| access).map_err(E::from)
    });
    drop(sink);
    let access = match written.and_then(|access| dir.replace(temp.as_name(), name).map(|()| access).map_err(E::from)) {
        Ok(access) => access,
        Err(e) => {
            // Best effort: the error that matters is the one above.
            let _ = dir.remove(temp.as_name());
            return Err(e);
        }
    };
    dir.sync().map(|()| access).map_err(|e| {
        E::from(IoRefusal::new(
            RefusalKind::DurabilityUnknown,
            format!("{name} was replaced, but the folder sync that makes it durable failed, so a crash may undo it: {e}"),
        ))
    })
}

/// Who may open a file that was written anew ([`DirCap::admit`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    /// Whom the file it replaced let in, or any new file does.
    #[default]
    AsBefore,
    /// Its owner alone: who else might could not be kept with it.
    OwnerOnly,
}

impl Access {
    /// What a person is told of it; nothing where all is as before.
    pub fn told(self) -> Option<crate::Message> {
        let text = "Who else may open the file could not be kept with it, so only you can open it now. Give the others their rights again if they need it.";
        (self == Access::OwnerOnly).then(|| crate::Message::new(text))
    }
}

/// What a caller found at a destination when it looked: all that [`write_durable_over`] may replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// No file.
    Nothing,
    /// A file whose bytes have this BLAKE3 hash.
    File([u8; 32]),
}

/// [`write_durable`], but over nothing that the caller has not looked at: refused, `name` left as it is, when a file is there
/// though nothing was `found` ([`RefusalKind::AlreadyExists`]), or when what is there is not what was found
/// ([`RefusalKind::Changed`]).
///
/// The file is told by its content, not by its identity: one with the same bytes is no loss.
///
/// - **Nothing found.** The finished file takes the name by [`DirCap::publish_new`], so a file that appears at any moment stays.
///   Where a folder has no such step (FAT and exFAT on some systems) the name is claimed first: an empty file is made under it,
///   which fails if any is there, and written over at once while it is still empty; another's that got there is refused as above.
/// - **A file found.** The finished file is swapped with it ([`DirCap::exchange`]) and what came out is read: it is removed only
///   if it is what was found, else swapped back, and the folder synced before that is said. For that moment readers see the new
///   file; a crash in it leaves the new file under `name` and what was there beside it, as `<name>.<n>.fmc-tmp`, not lost. No
///   file is ever removed but this call's own and the one that was found. When it cannot be swapped back, when that is not
///   confirmed, or when others write there at that very moment, the refusal is [`RefusalKind::InDoubt`] and tells what is where
///   ([`Doubt`]); what is not under `name` is kept beside it as `<stem> (kept).<ending>`, or under the temporary name if it
///   cannot be given that one.
/// - **Where a folder swaps no files** (Windows, some network drives) the file there is read, and if it is what was found it is
///   taken aside in one step ([`DirCap::take_aside`]), as `<stem> (replaced).<ending>`; the finished file then takes the free name in a step
///   that replaces nothing. What was taken aside is looked at once more: another's, renamed there or written into at the last
///   moment, is given its name back, by a step that replaces nothing either; where that cannot be, because the name is another's by
///   then or a scanner holds the file, it stays aside, which is told. No file of anybody's is ever written over.
///   Between the two steps **no file has the name**, for a few system calls, or on Windows while a scanner holds the new file, about a second at most: killed there, it leaves the one that was found aside,
///   and the finished one as a temporary file.
/// - **Where a folder has none of these steps** (FAT and exFAT on some systems) the file is read and at once replaced. What another program
///   renames onto the name, or writes into the file, between that last look and the rename, a few system calls, is lost;
///   nothing here can prevent it, or tell of it.
///
/// Killed at any point, it leaves under `name` what was there, or the whole new file, never a part of one; none only where files are
/// not swapped, as said, and an empty one only where a new name had to be claimed. A write that fails leaves that one too, and its refusal says so.
///
/// What another program writes into the old file through a handle it has open, in the moment that file is replaced and goes, may be
/// lost, on every system: nobody here can see such a handle, and every replaced file would have to be kept. Our own programs
/// keep each other out by a map's lock.
pub fn write_durable_over(dir: &dyn DirCap, name: &Name, found: Found, bytes: &[u8]) -> Result<Access, IoRefusal> {
    let (temp, mut sink) = create_temporary(dir, name)?;
    let written = sink.write_all(bytes).and_then(|()| {
        let access = dir.admit(&temp, name);
        sink.sync_all().map(|()| access)
    });
    drop(sink);
    finish_over(dir, temp.as_name(), name, found, written, || blake3::hash(bytes))
}

/// [`write_durable_over`] with the content streamed by `write`, as [`write_durable_with`] has it: for what is worked out while it
/// is written and takes a while, such as an export. What another program puts there in that time stays.
pub fn write_durable_over_with<E: From<IoRefusal>>(
    dir: &dyn DirCap,
    name: &Name,
    found: Found,
    write: impl FnOnce(&mut dyn Sink) -> Result<(), E>,
) -> Result<Access, E> {
    let (temp, sink) = create_temporary(dir, name)?;
    let mut sink = Hashed { sink, hash: blake3::Hasher::new() };
    let written = write(&mut sink).and_then(|()| {
        let access = dir.admit(&temp, name);
        sink.sink.sync_all().map(|()| access).map_err(E::from)
    });
    let Hashed { sink, hash } = sink;
    drop(sink);
    finish_over(dir, temp.as_name(), name, found, written, || hash.finalize())
}

/// A sink that hashes what is written to it.
struct Hashed {
    sink: Box<dyn Sink>,
    hash: blake3::Hasher,
}

impl Sink for Hashed {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        self.sink.write_all(bytes)?;
        self.hash.update(bytes);
        Ok(())
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        self.sink.sync_data()
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        self.sink.sync_all()
    }
}

/// The end of a write over what was `found`: `temp`, `written` whole or not, put at `name`, or removed; `new` is the hash of what
/// is in it.
fn finish_over<E: From<IoRefusal>>(
    dir: &dyn DirCap,
    temp: &Name,
    name: &Name,
    found: Found,
    written: Result<Access, E>,
    new: impl FnOnce() -> [u8; 32],
) -> Result<Access, E> {
    let published = written.and_then(|access| match publish_over(dir, temp, name, found, new) {
        // It stays: not surely all there is of what it holds.
        Err(Unpublished::InDoubt(e)) => Ok(Err(e)),
        Err(Unpublished::Clean(e)) => Err(e.into()),
        Ok(old) => Ok(Ok((old, access))),
    });
    let (old, access) = match published {
        Ok(published) => published?,
        Err(e) => {
            // Best effort: the error that matters is the one above.
            let _ = dir.remove(temp);
            return Err(e);
        }
    };
    let synced = dir.sync();
    // What was found. Taken aside, it stays while the new file is not sure to have the name: a crash could leave neither.
    let beside = match old {
        Some(aside) if synced.is_err() && !aside.is_reserved() => format!("; what was there is beside it as {}", keep(dir, &aside, name)),
        Some(old) => dir.remove(&old).map(|()| String::new()).unwrap_or_default(),
        None => String::new(),
    };
    synced.map(|()| access).map_err(|e| {
        E::from(IoRefusal::new(
            RefusalKind::DurabilityUnknown,
            format!("{name} was written, but the folder sync that makes it durable failed, so a crash may undo it{beside}: {e}"),
        ))
    })
}

/// Why [`publish_over`] did not publish.
enum Unpublished {
    /// What was under the name is there, durably as before. The temporary file is this call's own.
    Clean(IoRefusal),
    /// It is not, or not surely so; the file beside it stays.
    InDoubt(IoRefusal),
}

impl From<IoRefusal> for Unpublished {
    fn from(e: IoRefusal) -> Self {
        Unpublished::Clean(e)
    }
}

/// Puts the finished `temp`, whose content has the hash `new`, at `name`, over what was `found` alone: what that is called now,
/// if it still has a name.
fn publish_over(dir: &dyn DirCap, temp: &Name, name: &Name, found: Found, new: impl FnOnce() -> [u8; 32]) -> Result<Option<Name>, Unpublished> {
    let changed = || IoRefusal::new(RefusalKind::Changed, format!("{name} is not the file that was looked at"));
    let looked = match found {
        Found::Nothing => {
            if dir.publish_new(temp, name)? {
                return Ok(None);
            }
            return Ok(over_claim(dir, temp, name).map(|()| None)?);
        }
        Found::File(digest) => digest,
    };
    let gone = |e: IoRefusal| if e.kind() == RefusalKind::NotFound { changed() } else { e };
    if !dir.exchange(temp, name).map_err(gone)? {
        let before = dir.mark(name).map_err(gone)?;
        if digest_at(dir, name).map_err(gone)? != looked {
            return Err(changed().into());
        }
        if let Some(aside) = take_aside(dir, name).map_err(gone)? {
            return over_aside(dir, temp, name, aside, (looked, before), &changed).map(Some);
        }
        if dir.mark(name).map_err(gone)? != before {
            return Err(changed().into());
        }
        // No such step: at once replaced.
        dir.replace(temp, name)?;
        return Ok(None);
    }
    let why = match digest_at(dir, temp) {
        Ok(digest) if digest == looked => return Ok(Some(temp.clone())),
        Ok(_) => changed(),
        Err(e) => e,
    };
    Err(put_back(dir, temp, name, &new(), why))
}

/// Removes the file `name` if its content is what was looked at, by its hash: refused, with the file left as it is, when it is not
/// ([`RefusalKind::Changed`]). `Ok` says whether the disk confirmed it.
///
/// The file is first taken out of the way in one step ([`DirCap::move_new`]), as `<name>.removed`, and read there, so whatever has
/// the name at that moment is what is looked at. Another's, and one that cannot be removed then, is given the name back, or,
/// where that is taken again, stays beside it, which is told ([`RefusalKind::InDoubt`]). A folder without that step removes
/// nothing ([`RefusalKind::Denied`]). Stopped in between, it leaves the file aside: [`was_called`] tells its name.
pub fn remove_looked_at(dir: &dyn DirCap, name: &Name, looked: [u8; 32]) -> Result<bool, IoRefusal> {
    let denied = |why: &str| IoRefusal::new(RefusalKind::Denied, format!("remove {name}: {why}"));
    for n in 1..=TEMP_ATTEMPTS {
        let aside = name.with_suffix(&if n == 1 { ASIDE.to_owned() } else { format!("{ASIDE}{n}") })?;
        match dir.move_new(name, &aside) {
            Err(e) if e.kind() == RefusalKind::AlreadyExists => continue,
            Err(e) => return Err(e),
            Ok(false) => return Err(denied("this folder cannot take a file aside in one step")),
            Ok(true) => {}
        }
        let removed = digest_at(dir, &aside).and_then(|digest| {
            if digest == looked { dir.remove(&aside) } else { Err(IoRefusal::new(RefusalKind::Changed, format!("{name} is not the file that was looked at"))) }
        });
        let Err(why) = removed else { return Ok(dir.sync().is_ok()) };
        let back = matches!(dir.move_new(&aside, name), Ok(true));
        let sure = dir.sync().is_ok();
        return Err(if back { why } else { IoRefusal::in_doubt(name, Doubt::Others { kept: aside, sure }, &why) });
    }
    Err(denied("no name is free to take it aside"))
}

/// What [`remove_looked_at`] adds to the name of a file it takes aside.
const ASIDE: &str = ".removed";

/// The name of the file that [`remove_looked_at`] left aside as `aside`, stopped in between.
pub fn was_called(aside: &Name) -> Option<Name> {
    let (name, n) = aside.as_str().rsplit_once(ASIDE)?;
    n.bytes().all(|b| b.is_ascii_digit()).then(|| Name::new(name).ok())?
}

/// Puts `temp` at `name`, which no file has, in a folder with no step for that: claims the name with an empty file and writes
/// over it. What is not empty then is another's, and stays. A write that fails leaves the claim, which is told: between a look at
/// it and its removal it could be another's as well.
fn over_claim(dir: &dyn DirCap, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
    drop(dir.create_new(name)?);
    let left = |e: IoRefusal| IoRefusal::new(e.kind, format!("{}; an empty file is left as {name}", e.detail));
    // By what is in it: an empty file holds nothing to lose, and FAT gives one no identity to know it by.
    let mark = digest_at(dir, name).and_then(|digest| Ok((digest, dir.mark(name)?)));
    let (digest, mark) = mark.map_err(left)?;
    if digest != blake3::hash(b"") || mark.is_some_and(|(_, stamp)| stamp.len > 0) {
        return Err(IoRefusal::new(RefusalKind::AlreadyExists, format!("write {name}: another program put a file there")));
    }
    dir.replace(temp, name).map_err(left)
}

/// Takes the file `name` aside, over no other file: what it is called then; `None` where the folder has no such step.
fn take_aside(dir: &dyn DirCap, name: &Name) -> Result<Option<Name>, IoRefusal> {
    for n in 1..=TEMP_ATTEMPTS {
        // A name too long for it is one that is replaced the other way.
        let Ok(aside) = sibling(name, "replaced", n) else { return Ok(None) };
        match dir.take_aside(name, &aside) {
            Ok(taken) => return Ok(taken.then_some(aside)),
            Err(e) if e.kind() == RefusalKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(IoRefusal::new(RefusalKind::Denied, format!("replace {name}: no name is free to take it aside")))
}

/// Gives `temp` the free name `name`, whose file was taken `aside` and is to be the one whose content has the hash and which had the mark
/// `looked`: what is aside, to be removed. Another's goes back.
fn over_aside(
    dir: &dyn DirCap,
    temp: &Name,
    name: &Name,
    aside: Name,
    looked: ([u8; 32], Option<(FileId, FileStamp)>),
    changed: &dyn Fn() -> IoRefusal,
) -> Result<Name, Unpublished> {
    let as_looked_at = || match digest_at(dir, &aside) {
        Ok(digest) if digest == looked.0 => Ok(()),
        Ok(_) => Err(changed()),
        Err(e) => Err(e),
    };
    // No file has the name now, so its mark is asked, which is quick, and its content only where that does not tell.
    let same = if looked.1.is_some() && dir.mark(&aside).is_ok_and(|now| now == looked.1) { Ok(()) } else { as_looked_at() };
    let published = same.and_then(|()| match dir.publish_new(temp, name) {
        Ok(true) => Ok(()),
        Ok(false) => Err(IoRefusal::new(RefusalKind::Io, format!("{name} could not be given to the new file"))),
        Err(e) if e.kind() == RefusalKind::AlreadyExists => Err(changed()),
        Err(e) => Err(e),
    });
    if let Err(why) = published {
        let left = give_back(dir, &aside, name, why);
        // Nothing of it was saved, whatever else is told.
        let _ = dir.remove(temp);
        return Err(left);
    }
    // What was written into it meanwhile through a handle on it.
    let Err(why) = as_looked_at() else { return Ok(aside) };
    let (kept, sure) = keep_surely(dir, &aside, name);
    Err(Unpublished::InDoubt(IoRefusal::in_doubt(name, Doubt::NotPutBack { kept, sure }, &why)))
}

/// Gives what was taken `aside` its name back, and says how that came out. Only by a step that refuses a name another file has: a look
/// whether it is free tells nothing of the next moment. What cannot go back stays where it is, which is told.
fn give_back(dir: &dyn DirCap, aside: &Name, name: &Name, why: IoRefusal) -> Unpublished {
    let kept = aside.clone();
    let back = dir.publish_new(aside, name);
    let doubt = if matches!(back, Ok(true)) {
        if dir.sync().is_ok() {
            return Unpublished::Clean(why);
        }
        Doubt::PutBackUnsure { kept }
    } else {
        let sure = surely(dir, aside);
        match dir.open_read(name) {
            Ok(_) => Doubt::Others { kept, sure },
            Err(e) if e.kind() == RefusalKind::NotFound => Doubt::Nothing { kept, sure },
            // One that cannot be read just now.
            Err(_) if back.is_err_and(|e| e.kind() == RefusalKind::AlreadyExists) => Doubt::Others { kept, sure },
            Err(_) => Doubt::Unknown { kept, sure },
        }
    };
    Unpublished::InDoubt(IoRefusal::in_doubt(name, doubt, &why))
}

/// Swaps what is called `temp` back to `name`, where the file whose bytes have the hash `new` is now, and says how that came
/// out: by whether it was swapped, as somebody may have written there in the meantime, and by what each name holds. What cannot
/// be read is nobody's in particular.
fn put_back(dir: &dyn DirCap, temp: &Name, name: &Name, new: &[u8; 32], why: IoRefusal) -> Unpublished {
    let back = matches!(dir.exchange(temp, name), Ok(true));
    // Whether it is the new one, if it can be read.
    let is_new = |name| digest_at(dir, name).ok().map(|d| d == *new);
    let out = is_new(temp);
    if back && out == Some(true) {
        // Before the refusal says that the file is as it was, and before the new one is removed.
        return match dir.sync() {
            Ok(()) => Unpublished::Clean(why),
            Err(_) => Unpublished::InDoubt(IoRefusal::in_doubt(name, Doubt::PutBackUnsure { kept: temp.clone() }, &why)),
        };
    }
    let there = is_new(name);
    let (kept, sure) = keep_surely(dir, temp, name);
    let doubt = match (out, there) {
        (Some(false), Some(true)) => Doubt::NotPutBack { kept, sure },
        (Some(false), Some(false)) => Doubt::Others { kept, sure },
        _ => Doubt::Unknown { kept, sure },
    };
    Unpublished::InDoubt(IoRefusal::in_doubt(name, doubt, &why))
}

/// [`keep`], and whether the disk confirmed that the file is there under that name.
fn keep_surely(dir: &dyn DirCap, temp: &Name, name: &Name) -> (Name, bool) {
    let kept = keep(dir, temp, name);
    let sure = surely(dir, &kept);
    (kept, sure)
}

/// Whether the disk confirmed that the file `kept` is there under that name, with what is in it.
fn surely(dir: &dyn DirCap, kept: &Name) -> bool {
    // Another program may not have synced what it wrote.
    let written = dir.open_append(kept).and_then(|mut file| file.sync_all());
    dir.sync().is_ok() && written.is_ok()
}

/// The `n`th name for a file beside `name` that says what became of it: `<stem> (<word>).<ending>`.
fn sibling(name: &Name, word: &str, n: u32) -> Result<Name, IoRefusal> {
    let whole = name.as_str();
    let (stem, ending) = whole.rfind('.').filter(|at| *at > 0).map_or((whole, ""), |at| whole.split_at(at));
    Name::new(&if n == 1 { format!("{stem} ({word}){ending}") } else { format!("{stem} ({word} {n}){ending}") })
}

/// Gives the file `temp` a name its person knows it by, after `name`'s, over no other file: that name, or `temp` where it stays.
fn keep(dir: &dyn DirCap, temp: &Name, name: &Name) -> Name {
    for n in 1..=TEMP_ATTEMPTS {
        let Ok(kept) = sibling(name, "kept", n) else { break };
        match dir.publish_new(temp, &kept) {
            Ok(true) => return kept,
            Err(e) if e.kind() == RefusalKind::AlreadyExists => {}
            _ => break,
        }
    }
    temp.clone()
}

/// The BLAKE3 hash of the bytes of the file `name`.
fn digest_at(dir: &dyn DirCap, name: &Name) -> Result<[u8; 32], IoRefusal> {
    let mut source = dir.open_read(name)?;
    let (mut hash, mut chunk) = (blake3::Hasher::new(), vec![0u8; 64 * 1024]);
    loop {
        let n = source.read(&mut chunk)?;
        match chunk.get(..n) {
            Some([]) => return Ok(hash.finalize()),
            Some(read) => {
                hash.update(read);
            }
            None => return Err(IoRefusal::new(RefusalKind::Io, "a read reported more bytes than its buffer holds")),
        }
    }
}

/// A new temporary sibling of `name`, created exclusively.
fn create_temporary(dir: &dyn DirCap, name: &Name) -> Result<(TempName, Box<dyn Sink>), IoRefusal> {
    temporary(name, |temp| dir.create_temporary(temp))
}

/// What `make` makes under the first temporary name beside `name` that is free, and that name.
fn temporary<T>(name: &Name, make: impl Fn(&TempName) -> Result<T, IoRefusal>) -> Result<(TempName, T), IoRefusal> {
    let mut last = None;
    for _ in 0..TEMP_ATTEMPTS {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = TempName(name.with_suffix(&format!(".{n}{TEMP_SUFFIX}"))?);
        match make(&temp) {
            Ok(made) => return Ok((temp, made)),
            Err(e) if e.kind() == RefusalKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| IoRefusal::new(RefusalKind::AlreadyExists, format!("no free temporary name for {name}"))))
}

/// A folder the app owns entirely: nothing but our capabilities writes to it, so every file in it
/// with a reserved name is a leftover of an interrupted [`write_durable`]. The recovery folder is one
/// (§3.5); a user's folder never is.
pub struct OwnedDir {
    dir: Box<dyn DirCap>,
}

impl OwnedDir {
    /// Declares `dir` owned. **Only the authority for app-private storage calls this** (§4.2), for the
    /// folders it creates under the app's data folder; saves and exports get a [`ReplaceTarget`].
    pub fn new(dir: Box<dyn DirCap>) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &dyn DirCap {
        self.dir.as_ref()
    }

    /// Removes every file with a reserved name, the leftovers of interrupted atomic writes, and
    /// returns how many it removed. The removals are durable only after [`DirCap::sync`].
    ///
    /// Call it only when no atomic write into this folder can be running (for the recovery folder:
    /// the journal, at start, holding the folder's lock); it would otherwise remove a write's
    /// temporary file, and that write would fail.
    pub fn sweep_temporaries(&self) -> Result<usize, IoRefusal> {
        let mut removed = 0;
        for entry in self.dir.list()? {
            if entry.name.is_reserved() {
                match self.dir.remove(&entry.name) {
                    Ok(()) => removed += 1,
                    Err(e) if e.kind() == RefusalKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_single_portable_components() {
        for ok in ["HEAD", "seg-000398.fmj", "cp-000412.fmap.tmp", ".hidden", "conifer", "com10", "Ünïcødé"] {
            assert!(Name::new(ok).is_ok(), "{ok:?} should be accepted");
        }
        let long = "a".repeat(NAME_MAX + 1);
        for bad in
            ["", ".", "..", "a/b", "a\\b", "/abs", "C:", "a:stream", "nul\0", "line\n", "trail.", "trail ", "NUL", "con.txt", "Lpt1", "COM9.log", "x?", &long]
        {
            assert_eq!(Name::new(bad).map_err(|e| e.kind()), Err(RefusalKind::InvalidName), "{bad:?} should be refused");
        }
    }
}
