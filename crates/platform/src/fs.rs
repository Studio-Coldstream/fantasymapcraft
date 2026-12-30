//! The native [`DirCap`]: a directory of the real file system, over `std::fs` (architecture §3.5,
//! "Durable primitives").
//!
//! What each operation makes durable, per system. [`DirCap::replace`] is the operating system's
//! rename (atomic on the file systems below) and nothing more; [`DirCap::sync`] is the durability
//! barrier for names, and it returns an error, never `Ok`, where the system refuses it.
//!
//! What is shown and what is assumed: the calls below are what each system documents for
//! durability. The journal's process kill test (`kill_test_real_process`, roadmap P0b) runs on this
//! type on each system CI covers: a process killed anywhere loses nothing it acknowledged, and the
//! next one starts on what it left. That a **power loss** after these calls keeps the change is,
//! on every system, still an **assumption**: a killed process leaves its writes with the system,
//! synced or not, so only a power cut could show it. The in-memory kill test checks the protocol
//! under the durability model `testkit::memfs` assumes instead.
//!
//! - **Linux and other Unix systems.** [`Sink::sync_data`] and [`Sink::sync_all`] are `fdatasync`
//!   and `fsync`. [`DirCap::sync`] opens the directory and `fsync`s it, which POSIX systems use to
//!   make creates, renames and removes in it durable (assumed for ext4, XFS, Btrfs).
//! - **macOS and iOS.** As Unix, but the standard library's `sync_all` and `sync_data` issue
//!   `fcntl(F_FULLFSYNC)`, which also flushes the drive's cache; [`DirCap::sync`] issues it on the
//!   directory (APFS, HFS+). Unlike craft-atomic, unsupported full file sync is returned as an
//!   error: stable std has no safe plain-fsync API on Apple, and this crate forbids unsafe and
//!   adds no dependencies. That APFS accepts it on a directory is unverified; if it refuses, `sync`
//!   reports the error.
//! - **Windows.** `sync_all` and `sync_data` are `FlushFileBuffers`. [`DirCap::sync`] opens the
//!   directory itself (`FILE_FLAG_BACKUP_SEMANTICS`, read and write access) and calls
//!   `FlushFileBuffers` on it. **Assumption, not a documented guarantee:** that on NTFS and ReFS this
//!   commits the directory's metadata, the creates, renames and removes in it. Microsoft documents
//!   flushing files, not this guarantee for directories, and a process kill test cannot check it
//!   (it needs a power cut). On other file systems (FAT, exFAT, network shares) the call may fail, and the error is
//!   returned. The rename is the standard library's replacing rename, without
//!   `MOVEFILE_WRITE_THROUGH`, which needs `unsafe` or a new dependency; the directory flush that
//!   follows in [`fantasymapcraft_base::io::write_durable`] is relied on instead.
//!
//! **Over a file others may write** ([`fantasymapcraft_base::io::write_durable_over`]). [`DirCap::publish_new`] and
//! [`DirCap::exchange`] are one step each on Linux and macOS, `renameat2` and `renameatx_np`, where the file system has them
//! (ext4, XFS, Btrfs, tmpfs and APFS do). Elsewhere a new name is taken by a hard link ([`DirCap::publish_new`]), one step too
//! and so on Windows' NTFS, and on Windows' other drives by its rename that does not replace. Where none of these is, on
//! FAT and exFAT under macOS for one, the name is claimed with an empty file made exclusively, which is then written over while
//! it is empty; with that comes the gap below, and a crash in between leaves the empty file.
//!
//! Windows swaps no files, nor do many network drives and FAT and exFAT. There the file is looked at, taken aside in one step
//! ([`DirCap::take_aside`]) and looked at again, and the new one takes the free name in a step that replaces nothing: what another
//! program renames onto the name or writes into the file, at whatever moment, is given its name back or kept beside it. **What is left:** for
//! a few system calls, or while a scanner holds the new file, about a second at most, no file has the name, and a crash then leaves the old one as `<stem> (replaced).<ending>` and the new
//! one under its temporary name. Windows' `ReplaceFileW` does the two renames in one call, and is not all or nothing either (its
//! documented errors 1176 and 1177); it needs `unsafe`, and no crate here wraps it. FAT and exFAT under macOS, and
//! beneath an automation root on Windows, have no step that gives a name only while it is free: there the old way is left, a look and at once the
//! rename that replaces, and what comes between the two is lost.
//!
//! **Who may read them** (Unix): a file written anew has the rights of the one it replaces, and until it is finished it is its
//! owner's alone (`access`).
//!
//! Names reserved for temporary files are refused by `create_new`, `open_append` and `replace`'s
//! destination ([`Name::ensure_unreserved`]); only `create_temporary` makes them.
//!
//! **Confinement.** Operations join the directory's path with a [`Name`], which cannot climb out of
//! it, but they resolve that path again on every call, so a symbolic link placed in the directory, or
//! a swap of the directory itself, redirects them. So a `NativeDir` is handed only folders the app
//! owns (the recovery folder) or the user named; the automation roots' folders are handle-relative
//! ([`crate::authority`]).

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use fantasymapcraft_base::io::{Access, DirCap, Entry, EntryKind, FileId, FileStamp, IoRefusal, LockGuard, Name, RefusalKind, Sink, Source, TempName};

/// A directory of the native file system, as a [`DirCap`].
#[derive(Debug, Clone)]
pub struct NativeDir {
    path: PathBuf,
}

impl NativeDir {
    /// The existing directory at `path`.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, IoRefusal> {
        let path = path.into();
        let meta = std::fs::metadata(&path).map_err(|e| refusal("open folder", &path, &e))?;
        if !meta.is_dir() {
            return Err(IoRefusal::new(RefusalKind::NotFound, format!("open folder {}: not a folder", path.display())));
        }
        Ok(Self { path })
    }

    /// The directory's path, for messages.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn join(&self, name: &Name) -> PathBuf {
        self.path.join(name.as_str())
    }

    fn create_exclusive(&self, name: &Name, options: &mut OpenOptions) -> Result<Box<dyn Sink>, IoRefusal> {
        let path = self.join(name);
        let file = options.write(true).create_new(true).open(&path).map_err(|e| refusal("create", &path, &e))?;
        Ok(Box::new(NativeFile { file, path }))
    }
}

impl DirCap for NativeDir {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        let list_err = |e: &std::io::Error| refusal("list", &self.path, e);
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&self.path).map_err(|e| list_err(&e))? {
            let entry = entry.map_err(|e| list_err(&e))?;
            let Some(name) = entry.file_name().to_str().and_then(|n| Name::new(n).ok()) else {
                continue;
            };
            let file_type = match entry.file_type() {
                Ok(kind) => kind,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(list_err(&e)),
            };
            let kind = if file_type.is_file() {
                EntryKind::File
            } else if file_type.is_dir() {
                EntryKind::Dir
            } else {
                EntryKind::Other
            };
            out.push(Entry { name, kind });
        }
        Ok(out)
    }

    fn unlisted(&self) -> Result<Vec<String>, IoRefusal> {
        let list_err = |e: &std::io::Error| refusal("list", &self.path, e);
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&self.path).map_err(|e| list_err(&e))? {
            let name = entry.map_err(|e| list_err(&e))?.file_name();
            if name.to_str().is_none_or(|n| Name::new(n).is_err()) {
                out.push(name.to_string_lossy().into_owned());
            }
        }
        Ok(out)
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        let path = self.join(name);
        let file = File::open(&path).map_err(|e| refusal("open", &path, &e))?;
        Ok(Box::new(NativeFile { file, path }))
    }

    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        self.create_exclusive(name, &mut OpenOptions::new())
    }

    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, crate::access::PRIVATE);
        self.create_exclusive(temp.as_name(), &mut options)
    }

    /// See [`crate::access`]. Through the temporary file's own handle, opened again.
    fn admit(&self, temp: &TempName, name: &Name) -> Access {
        #[cfg(unix)]
        {
            let Ok(file) = OpenOptions::new().write(true).open(self.join(temp.as_name())) else { return Access::OwnerOnly };
            let path = self.join(name);
            // Nothing but a file has rights to pass on, and opening a pipe would wait.
            let old = std::fs::metadata(&path).and_then(|m| if m.is_file() { File::open(&path) } else { Err(std::io::ErrorKind::NotFound.into()) });
            crate::access::give(&file, old, || {
                let trial = self.path.join(crate::access::trial_name());
                let made = OpenOptions::new().write(true).create_new(true).open(&trial)?;
                std::fs::remove_file(&trial).map(|()| made)
            })
        }
        #[cfg(not(unix))]
        {
            let _ = (temp, name);
            Access::AsBefore
        }
    }

    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        let path = self.join(name);
        let file = OpenOptions::new().append(true).open(&path).map_err(|e| refusal("open for appending", &path, &e))?;
        Ok(Box::new(NativeFile { file, path }))
    }

    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        name.ensure_unreserved()?;
        let (from, to) = (self.join(temp), self.join(name));
        rename_file(&from, &to).map_err(|e| refusal(&format!("rename {} to", from.display()), &to, &e))
    }

    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        name.ensure_unreserved()?;
        let (from, to) = (self.join(temp), self.join(name));
        let done = renamed(Rename::New, &from, &to)
            .and_then(|done| if done { Ok(true) } else { linked(link_free(|| std::fs::hard_link(&from, &to)), || std::fs::remove_file(&from)) })
            .and_then(|done| if done { Ok(true) } else { moved_to_free(&from, &to) });
        done.map_err(|e| refusal(&format!("rename {} to", from.display()), &to, &e))
    }

    fn move_new(&self, from: &Name, to: &Name) -> Result<bool, IoRefusal> {
        to.ensure_unreserved()?;
        let (from, to) = (self.join(from), self.join(to));
        let moved = renamed(Rename::New, &from, &to).and_then(|done| if done { Ok(true) } else { moved_to_free(&from, &to) });
        moved.map_err(|e| refusal(&format!("rename {} to", from.display()), &to, &e))
    }

    fn exchange(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        name.ensure_unreserved()?;
        let (from, to) = (self.join(temp), self.join(name));
        renamed(Rename::Swap, &from, &to).map_err(|e| refusal(&format!("swap {} with", from.display()), &to, &e))
    }

    fn take_aside(&self, name: &Name, aside: &Name) -> Result<bool, IoRefusal> {
        aside.ensure_unreserved()?;
        let (from, to) = (self.join(name), self.join(aside));
        let taken = writable(std::fs::metadata(&from)).and_then(|()| renamed(Rename::New, &from, &to)).and_then(|done| {
            let ways = Aside {
                // Windows' own rename does not replace unless it is told to, on every drive.
                free_names: || if cfg!(windows) { Ok(()) } else { std::fs::hard_link(&from, &to).and_then(|()| std::fs::remove_file(&to)) },
                claim: || OpenOptions::new().write(true).create_new(true).open(&to).map(drop),
                rename: || rename_file(&from, &to),
                unclaim: || std::fs::remove_file(&to),
            };
            if done { Ok(true) } else { ways.take() }
        });
        taken.map_err(|e| refusal(&format!("rename {} to", from.display()), &to, &e))
    }

    fn mark(&self, name: &Name) -> Result<Option<(FileId, FileStamp)>, IoRefusal> {
        let path = self.join(name);
        File::open(&path).and_then(|file| mark_of(&file)).map(Some).map_err(|e| refusal("look at", &path, &e))
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        let path = self.join(name);
        std::fs::remove_file(&path).map_err(|e| refusal("remove", &path, &e))
    }

    fn sync(&self) -> Result<(), IoRefusal> {
        sync_dir(&self.path)
    }

    /// The lock is the file `name`, created if it is missing. The holder leaves it in place; only
    /// [`crate::authority::AppPrivate::clear_spent`] removes it, with its folder. Two holders must
    /// never lock two different files of one name, so a lock taken on a file that was removed
    /// meanwhile is let go and taken again ([`removed`]); on Windows the file cannot be removed
    /// while anyone has it open ([`open_lock`]).
    fn try_lock(&self, name: &Name) -> Result<Box<dyn LockGuard>, IoRefusal> {
        name.ensure_unreserved()?;
        take_lock(&self.join(name), &mut || {})
    }
}

pub(crate) fn sync_dir(path: &Path) -> Result<(), IoRefusal> {
    flush_dir(path).map_err(|e| refusal("sync folder", path, &e))
}

#[cfg(not(windows))]
pub(crate) fn flush_dir(path: &Path) -> std::io::Result<()> {
    File::open(path)?.sync_all()
}

/// `FlushFileBuffers` on a directory handle, which needs backup semantics to open a directory and write access to flush it: the
/// right to add files, or, where a user has only that (the root of a system drive), the one to add folders.
#[cfg(windows)]
pub(crate) fn flush_dir(path: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ADD_SUBDIRECTORY_AND_SYNCHRONIZE: u32 = 0x4 | 0x0010_0000;
    let mut options = OpenOptions::new();
    options.read(true).write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    match options.open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => options.access_mode(FILE_ADD_SUBDIRECTORY_AND_SYNCHRONIZE).open(path)?.sync_all(),
        dir => dir?.sync_all(),
    }
}

/// How often a lock is taken again when its file was removed between opening and locking it.
const LOCK_TRIES: usize = 8;

/// [`DirCap::try_lock`] on the file at `path`; `opened` is called each time it was opened and is not locked yet.
fn take_lock(path: &Path, opened: &mut dyn FnMut()) -> Result<Box<dyn LockGuard>, IoRefusal> {
    let locked = || IoRefusal::new(RefusalKind::Locked, format!("lock {}: another process holds it", path.display()));
    for _ in 0..LOCK_TRIES {
        let file = open_lock(path).map_err(|e| refusal("lock", path, &e))?;
        opened();
        match file.try_lock() {
            Ok(()) if removed(&file, path).map_err(|e| refusal("lock", path, &e))? => {}
            Ok(()) => return Ok(Box::new(NativeLock { file })),
            Err(std::fs::TryLockError::WouldBlock) => return Err(locked()),
            Err(std::fs::TryLockError::Error(e)) => return Err(refusal("lock", path, &e)),
        }
    }
    Err(locked())
}

/// Opens the lock file at `path`, created if it is missing. On Windows without sharing its removal:
/// while a handle is open, removing the file fails.
fn open_lock(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ_AND_WRITE: u32 = 0x1 | 0x2;
        options.share_mode(FILE_SHARE_READ_AND_WRITE);
    }
    options.open(path)
}

/// Whether the open `file` is no longer the one at `path`: someone removed it, or the link it was opened through.
#[cfg(unix)]
fn removed(file: &File, path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let held = file.metadata()?;
    match std::fs::metadata(path) {
        Ok(named) => Ok((held.dev(), held.ino()) != (named.dev(), named.ino())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

/// Never: an open lock file cannot be removed here ([`open_lock`]).
#[cfg(not(unix))]
fn removed(_: &File, _: &Path) -> std::io::Result<bool> {
    Ok(false)
}

/// A held advisory lock: the open file whose operating-system lock it is (`File::try_lock`,
/// `flock` on Unix and `LockFileEx` on Windows). Explicitly unlock before closing: a child
/// started by another thread (including a native driver) can retain the open file description
/// between fork and exec, even though Rust opens the file close-on-exec.
struct NativeLock {
    file: File,
}

impl LockGuard for NativeLock {}

impl Drop for NativeLock {
    fn drop(&mut self) {
        // Drop cannot report an unlock error; closing the file remains the fallback.
        let _ = self.file.unlock();
    }
}

/// An open file: a [`Source`] or a [`Sink`], depending on how it was opened.
pub(crate) struct NativeFile {
    file: File,
    path: PathBuf,
}

impl NativeFile {
    /// `file`, opened at `path` (for messages).
    pub(crate) fn new(file: File, path: PathBuf) -> Self {
        Self { file, path }
    }
}

impl Source for NativeFile {
    fn file_len(&self) -> Result<u64, IoRefusal> {
        self.file.metadata().map(|m| m.len()).map_err(|e| refusal("read", &self.path, &e))
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
        loop {
            match self.file.read(buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                r => return r.map_err(|e| refusal("read", &self.path, &e)),
            }
        }
    }
}

impl Sink for NativeFile {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        self.file.write_all(bytes).map_err(|e| refusal("write", &self.path, &e))
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        self.file.sync_data().map_err(|e| refusal("sync", &self.path, &e))
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        self.file.sync_all().map_err(|e| refusal("sync", &self.path, &e))
    }
}

pub(crate) fn refusal(op: &str, path: &Path, e: &std::io::Error) -> IoRefusal {
    use std::io::ErrorKind as K;
    let kind = match e.kind() {
        K::NotFound => RefusalKind::NotFound,
        K::AlreadyExists => RefusalKind::AlreadyExists,
        K::PermissionDenied | K::ReadOnlyFilesystem => RefusalKind::Denied,
        K::StorageFull | K::QuotaExceeded => RefusalKind::StorageFull,
        _ => RefusalKind::Io,
    };
    IoRefusal::new(kind, format!("{op} {}: {e}", path.display()))
}

/// A rename that does not replace, in one step ([`rename_in`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rename {
    /// Only to a name no file has.
    New,
    /// Each file takes the other's name.
    Swap,
}

pub(crate) fn renamed(how: Rename, from: &Path, to: &Path) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        rename_in(rustix::fs::CWD, how, from, to)
    }
    #[cfg(not(unix))]
    {
        let _ = (how, from, to);
        Ok(false)
    }
}

/// `renameat2` (Linux) or `renameatx_np` (macOS and iOS) beneath `dir`; `Ok(false)`, nothing done, on other systems and on
/// file systems without it (many network ones).
#[cfg(unix)]
pub(crate) fn rename_in(dir: impl std::os::fd::AsFd, how: Rename, from: &Path, to: &Path) -> std::io::Result<bool> {
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios"))]
    {
        use rustix::io::Errno;
        let flags = match how {
            Rename::New => rustix::fs::RenameFlags::NOREPLACE,
            Rename::Swap => rustix::fs::RenameFlags::EXCHANGE,
        };
        let dir = dir.as_fd();
        match rustix::fs::renameat_with(dir, from, dir, to, flags) {
            Ok(()) => Ok(true),
            Err(e) if [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP].contains(&e) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios")))]
    {
        let _ = (dir, how, from, to);
        Ok(false)
    }
}

/// Runs `link`, which gives a file a name only while that is free, again while a scanner holds the file (Windows): each try refuses a
/// name that another program took in the wait.
pub(crate) fn link_free(link: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        retry_rename(link, std::thread::sleep)
    }
    #[cfg(not(windows))]
    {
        let mut link = link;
        link()
    }
}

/// The other way to a name no file has: a second name for the file (`link` refuses one that is taken, on Windows too), then
/// `remove` of its first, which a failure leaves behind as a crash would. `Ok(false)` where `link` was refused for another reason than a name that is
/// taken or a file that is not there: a file system without hard links.
pub(crate) fn linked(link: std::io::Result<()>, mut remove: impl FnMut() -> std::io::Result<()>) -> std::io::Result<bool> {
    let done = second_name(link)?;
    if done {
        #[cfg(windows)]
        let _ = retry_rename(&mut remove, std::thread::sleep);
        #[cfg(not(windows))]
        let _ = remove();
    }
    Ok(done)
}

/// A file that is written anew on Windows is not one that is marked read-only there: that is how a person protects it, and a rename
/// does not mind it. Elsewhere it is the folder that says what may be done with its names.
pub(crate) fn writable(meta: std::io::Result<std::fs::Metadata>) -> std::io::Result<()> {
    if cfg!(windows) && meta?.permissions().readonly() { Err(std::io::ErrorKind::PermissionDenied.into()) } else { Ok(()) }
}

/// The steps that take a file aside ([`DirCap::take_aside`]) where there is no exclusive rename: the new name is claimed with an empty file, made
/// only if none has it, and the file is renamed over that. A crash in between leaves the empty file.
pub(crate) struct Aside<N, C, R, U> {
    /// Whether a file can be given a name only while it is free, for the way back: tried with a second name, which goes again.
    pub(crate) free_names: N,
    pub(crate) claim: C,
    pub(crate) rename: R,
    pub(crate) unclaim: U,
}

impl<N, C, R, U> Aside<N, C, R, U>
where
    N: FnOnce() -> std::io::Result<()>,
    C: FnOnce() -> std::io::Result<()>,
    R: FnOnce() -> std::io::Result<()>,
    U: FnOnce() -> std::io::Result<()>,
{
    pub(crate) fn take(self) -> std::io::Result<bool> {
        if !second_name((self.free_names)())? {
            return Ok(false);
        }
        (self.claim)()?;
        (self.rename)().map(|()| true).inspect_err(|_| {
            // Empty, and nobody else's.
            let _ = (self.unclaim)();
        })
    }
}

/// Whether `link` gave a file a second name; `Ok(false)` where it was refused for another reason than a name that is taken or a
/// file that is not there: a file system without hard links.
pub(crate) fn second_name(link: std::io::Result<()>) -> std::io::Result<bool> {
    use std::io::ErrorKind as K;
    match link {
        Ok(()) => Ok(true),
        Err(e) if matches!(e.kind(), K::AlreadyExists | K::NotFound) => Err(e),
        Err(_) => Ok(false),
    }
}

/// Windows' own rename to a name no file has, for drives without hard links (FAT, exFAT, some network ones): `MoveFileExW`
/// without `MOVEFILE_REPLACE_EXISTING`, which `tempfile` calls (the standard library's rename replaces).
#[cfg(windows)]
fn moved_to_free(from: &Path, to: &Path) -> std::io::Result<bool> {
    use std::io::ErrorKind as K;
    let mut temp = tempfile::TempPath::try_from_path(from)?;
    // Removing it is the caller's.
    temp.disable_cleanup(true);
    match temp.persist_noclobber(to) {
        Ok(()) => Ok(true),
        Err(e) if matches!(e.error.kind(), K::AlreadyExists | K::NotFound | K::PermissionDenied | K::StorageFull) => Err(e.error),
        Err(_) => Ok(false),
    }
}

/// Elsewhere a file system that has neither the exclusive rename nor hard links has no such step.
#[cfg(not(windows))]
fn moved_to_free(_: &Path, _: &Path) -> std::io::Result<bool> {
    Ok(false)
}

/// Which file the open `file` is, its length and when it was last written.
pub(crate) fn mark_of(file: &File) -> std::io::Result<(FileId, FileStamp)> {
    let id = crate::authority::identity_of(file)?;
    Ok((FileId::new(id.0, u128::from(id.1)), stamp_of(&file.metadata()?)?))
}

/// A file's length and when it was last written.
pub(crate) fn stamp_of(meta: &std::fs::Metadata) -> std::io::Result<FileStamp> {
    let since = |e: std::time::SystemTimeError| -i128::try_from(e.duration().as_nanos()).unwrap_or(i128::MAX);
    let written = meta.modified()?.duration_since(std::time::UNIX_EPOCH).map_or_else(since, |d| i128::try_from(d.as_nanos()).unwrap_or(i128::MAX));
    Ok(FileStamp { len: meta.len(), written })
}

fn rename_file(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        retry_rename(|| std::fs::rename(from, to), std::thread::sleep)
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(from, to)
    }
}

// Adapted from storytold/craft-libs 2d9d096, RenameRetry::platform and retry_rename.
// Seven retries after the first attempt; exponential backoff capped at 200 ms.
#[cfg(any(windows, test))]
fn retry_rename(mut rename: impl FnMut() -> std::io::Result<()>, mut sleep: impl FnMut(std::time::Duration)) -> std::io::Result<()> {
    let mut delay_ms = 10;
    let mut left = 7;
    loop {
        match rename() {
            Err(e) if transient_windows_lock(&e) && left > 0 => {
                left -= 1;
                sleep(std::time::Duration::from_millis(delay_ms));
                delay_ms = (delay_ms * 2).min(200);
            }
            result => return result,
        }
    }
}

#[cfg(any(windows, test))]
fn transient_windows_lock(error: &std::io::Error) -> bool {
    // Windows ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
    error.kind() == std::io::ErrorKind::PermissionDenied || matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

#[cfg(test)]
mod tests {
    use super::retry_rename;
    use std::io::{Error, ErrorKind};

    /// A lock whose file is removed between opening and locking it, as clearing a spent folder may, still has one holder:
    /// on Unix it is taken again on the file that has the name now, on Windows the file cannot be removed.
    #[test]
    fn a_lock_whose_file_is_removed_meanwhile_still_has_one_holder() {
        use super::{RefusalKind, take_lock};
        let path = std::env::temp_dir().join(format!("fmc-platform-lock-removed-{}", std::process::id()));
        let mut once = true;
        let held = take_lock(&path, &mut || {
            if std::mem::take(&mut once) {
                assert_eq!(std::fs::remove_file(&path).is_ok(), cfg!(unix));
            }
        })
        .unwrap();
        let second = take_lock(&path, &mut || {}).map(drop);
        drop(held);
        let _ = std::fs::remove_file(&path);
        assert_eq!(second.unwrap_err().kind(), RefusalKind::Locked);
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_lock_releases_it_even_while_another_descriptor_is_open() {
        let path = std::env::temp_dir().join(format!("fmc-platform-lock-drop-{}", std::process::id()));
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).unwrap();
        file.try_lock().unwrap();
        // A fork retains the same open file description, just as this duplicate does.
        // Keep it alive without relying on a child's exec timing or a graphics driver.
        let retained = file.try_clone().unwrap();
        let guard = super::NativeLock { file };
        let contender = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
        assert!(matches!(contender.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
        drop(guard);
        let again = contender.try_lock();
        drop(contender);
        drop(retained);
        std::fs::remove_file(path).unwrap();
        again.unwrap();
    }

    #[test]
    fn rename_exhausts_retries_and_returns_last_error() {
        let mut attempts = 0;
        let mut pauses = Vec::new();
        let error = retry_rename(
            || {
                attempts += 1;
                assert!(attempts <= 8, "rename must stop after its retry budget");
                Err(Error::new(ErrorKind::PermissionDenied, attempts.to_string()))
            },
            |delay| pauses.push(delay),
        )
        .unwrap_err();
        assert!(attempts > 1);
        assert_eq!(attempts, pauses.len() + 1);
        assert_eq!(error.to_string(), attempts.to_string());
        assert!(pauses.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(pauses.iter().sum::<std::time::Duration>() < std::time::Duration::from_secs(1));
    }

    /// A file that another program puts under the name while a scanner's lock is waited for stays, and what was to go there stays too.
    #[test]
    fn a_file_that_comes_in_the_wait_for_a_free_name_stays() {
        let dir = std::env::temp_dir().join(format!("fmc-platform-wait-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (aside, name) = (dir.join("aside"), dir.join("name"));
        std::fs::write(&aside, b"old").unwrap();
        let mut held = true;
        let refused = retry_rename(
            || if std::mem::take(&mut held) { Err(Error::from_raw_os_error(32)) } else { std::fs::hard_link(&aside, &name) },
            |_| std::fs::write(&name, b"theirs").unwrap(),
        );
        let left = [&aside, &name].map(|file| std::fs::read(file).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((refused.unwrap_err().kind(), left), (ErrorKind::AlreadyExists, [b"old".to_vec(), b"theirs".to_vec()]));
    }

    #[test]
    fn rename_stops_on_success_or_non_lock_failure() {
        for code in [5, 32, 33] {
            let mut attempts = 0;
            assert!(
                retry_rename(
                    || {
                        attempts += 1;
                        if attempts == 1 { Err(Error::from_raw_os_error(code)) } else { Ok(()) }
                    },
                    |_| {}
                )
                .is_ok()
            );
            assert!(attempts > 1);
        }
        let error = retry_rename(|| Err(Error::new(ErrorKind::NotFound, "missing")), |_| panic!("must not retry")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }
}
