//! The native file authorities (architecture §4.2): the user's, one confined to the automation
//! roots (AGENTS.md rule 18), and the app's private storage.
//!
//! - [`UserAuthority`]: paths the user named on the command line (or, later, in a dialog), relative
//!   to the working folder, as the system resolves them.
//! - [`ConfinedAuthority`]: an agent's. Only files beneath its roots, resolved and checked **when
//!   they are opened**, relative to the root's open directory handle, so what was checked is what is
//!   used. Write roots are readable too.
//! - [`AppPrivate`]: the recovery folders and the maps folder, reached by no path any caller names.
//!
//! **What a confined request may be.** Before anything is opened, the path is refused if it holds
//! a `..` component, a component that is not a portable file name ([`Name::new`]: no `:` so no
//! Windows alternate data stream, no device name such as `NUL`, no trailing dot or space), or a
//! Windows prefix other than a drive letter (`\\?\`, `\\.\`, UNC shares). A relative path is taken
//! against the first write root. An absolute path must begin, component by component, with a
//! root as the operator gave it or as it resolved at start (symbolic links followed); anything
//! else is refused, including another drive, and including a path that only reaches a root
//! through a link the request itself names: refused rather than resolved, so no lookup outside the
//! roots is ever made. Case is compared exactly, so on a case-insensitive system a differently
//! cased spelling of a root is refused, never widened.
//!
//! **What confinement guarantees, per system.** The rest of the path is opened beneath the root's
//! directory handle by `cap-std`, which resolves each component itself and refuses any step out of
//! the root: a `..`, an absolute symbolic link, or a relative one that climbs out. A link that stays
//! inside the root is followed.
//!
//! - **Linux** (5.6 and later): `openat2` with `RESOLVE_BENEATH`, so the kernel enforces it,
//!   atomically: a swap of any component, at any moment, cannot redirect the open outside the root.
//!   Older kernels fall back to the next line's component-by-component walk.
//! - **macOS and other Unix systems**: component by component with `openat` and `O_NOFOLLOW`
//!   from the root's descriptor, reading each link itself, so a swap between two steps is seen by
//!   the next step, which is again relative to a descriptor inside the root: no window to escape.
//! - **Windows**: component by component with `NtCreateFile` relative to the root's handle
//!   (`RootDirectory`), junctions and symbolic links opened as reparse points and read rather than
//!   followed by the system. Directories are opened without `FILE_SHARE_DELETE`, so an open root
//!   or folder cannot be renamed or replaced while it is held. Guaranteed as cap-std implements it;
//!   not exercised here, as no Windows machine runs these tests yet.
//! - **Every system**: each root is **opened first**, and where it is (for matching absolute
//!   requests and for keeping app storage out) is then read from the opened handle itself (Linux
//!   `/proc/self/fd`, macOS `F_GETPATH`, Windows `GetFinalPathNameByHandleW`), so the checked path
//!   and the used directory cannot differ by a swap between a lookup and an open; there is no
//!   separate lookup. Replacing the root folder afterwards does not move the authority, which
//!   keeps the folder it opened. Other systems refuse automation roots.
//!
//! **Known gaps.** Reading a special file (a FIFO, a device) is refused, by a check before the
//! open and again on the opened handle; a FIFO swapped in between the two can make the open wait
//! for a writer (a hang, never an escape or a read outside the roots). A hard link inside a root to
//! a file outside it is the same file, as on any system; writes never go through an existing file
//! (they create a new temporary file and rename it over the name), so a hard link is replaced,
//! never written through. Appending and locks are not offered under the roots. A folder sync
//! goes through the folder's own handle (on Windows, reopened with write access); where the system
//! refuses that, the write reports its durability as unknown. A root moved into the app's private
//! folder **after** start by another process of the user keeps its handle: that needs write access
//! to the app's own folder, which no agent tool grants.
//!
//! **App-private storage** is outside the roots by construction: a [`ConfinedAuthority`] refuses to
//! start when a root and the app's data folder contain one another, and a link from a root into it
//! is a step out of the root, refused as any other. No request names it (decision O-9). "Contain"
//! is decided by **directory identity** (device and inode on Unix, volume serial number and file
//! index on Windows), not by spelling, so a bind mount, a second mount or another spelling of the
//! same folder is caught, and by the located paths besides:
//!
//! - the root is the app folder or inside it: the app folder's identity is among the root's
//!   ancestors (Unix: walked through the handles, `openat(fd, "..")` from the open root, so the
//!   chain is the one the kernel resolves; Windows: the ancestors of the root's located path,
//!   each opened and identified);
//! - the app folder is inside the root: the root's identity is among the app folder's ancestors
//!   (walked the same way);
//! - the root is another spelling of a folder inside the app folder (a bind mount of its recovery
//!   folder): the root's identity is among the app folder's own subfolders, up to four levels
//!   deep (it holds the recovery folders and nothing deeper); more than 65,536 of them refuses the
//!   start rather than guessing.
//!
//! The roots are checked at start; requests are checked as they are resolved, too: a request is
//! walked one folder at a time beneath its root, each folder opened beneath the last and refused
//! if its identity is the app folder's or any folder's or file's in it (taken at each request), so
//! the app folder mounted **beneath** a root (which no check of the root can see) is still never
//! reached; links are read and followed by the same walk, never above the root. On Unix, each
//! folder and the file read must also be the very entry their names showed before the open, so a
//! swap for a link cannot pass through unchecked folders; Windows metadata carries no identity, so
//! there the opened folder and file are checked against the app's folders only.
//!
//! The Windows ancestor walk opens paths (Windows has no `..` relative to a handle in the standard
//! library or cap-std): a rename of one of those ancestors during the start could hide an overlap.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use crate::RecoveryScan;
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use fantasymapcraft_base::io::{
    Access, Authority, AuthorityKind, DirCap, Entry, EntryKind, FileId, FileStamp, IoRefusal, Name, OwnedDir, PathRequest, RefusalKind, ReplaceTarget, Sink,
    Source, TempName,
};

pub use crate::maps::{RecentMaps, canonical_map_path, display_map_path, session_nonce};

use crate::fs::{NativeDir, NativeFile, flush_dir, refusal};

/// The most roots of each kind a confined authority takes.
pub const MAX_ROOTS: usize = 64;

/// The user's authority: any path the user named, relative to the working folder.
#[derive(Clone, Copy, Debug, Default)]
pub struct UserAuthority;

impl Authority for UserAuthority {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }

    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        let path = PathBuf::from(req.as_str());
        let file = std::fs::File::open(&path).map_err(|e| refusal("open", &path, &e))?;
        let meta = file.metadata().map_err(|e| refusal("open", &path, &e))?;
        if !meta.is_file() {
            return Err(IoRefusal::new(RefusalKind::Denied, format!("open {}: not a regular file", path.display())));
        }
        Ok(Box::new(NativeFile::new(file, path)))
    }

    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        let path = Path::new(req.as_str());
        let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| not_a_file(req))?;
        let name = Name::new(name)?;
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        Ok(ReplaceTarget { dir: Box::new(NativeDir::open(parent)?), name })
    }

    /// Its length and time of change, symbolic links followed, read without opening it.
    fn stat(&self, req: &PathRequest) -> Result<FileStamp, IoRefusal> {
        let path = PathBuf::from(req.as_str());
        std::fs::metadata(&path).and_then(|meta| crate::fs::stamp_of(&meta)).map_err(|e| refusal("stat", &path, &e))
    }

    /// The file's identity, symbolic links followed (R5 V3d, #360): its device and inode, read
    /// without opening it (so a FIFO cannot make it wait), on Unix; its volume serial number and
    /// file index, from the opened file, on Windows.
    fn identify(&self, req: &PathRequest) -> Result<FileId, IoRefusal> {
        let path = PathBuf::from(req.as_str());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::metadata(&path).map_err(|e| refusal("identify", &path, &e))?;
            Ok(FileId::new(i128::from(meta.dev()), u128::from(meta.ino())))
        }
        #[cfg(windows)]
        {
            let file = std::fs::File::open(&path).map_err(|e| refusal("identify", &path, &e))?;
            let id = identity_of(&file).map_err(|e| refusal("identify", &path, &e))?;
            Ok(FileId::new(id.0, u128::from(id.1)))
        }
    }
}

fn not_a_file(req: &PathRequest) -> IoRefusal {
    IoRefusal::new(RefusalKind::InvalidName, format!("{req}: names no file"))
}

/// One automation root: how the operator gave it, where its open directory is, and that directory.
struct Root {
    given: PathBuf,
    resolved: PathBuf,
    dir: Dir,
}

impl Root {
    /// Opens the folder first, then asks the system where the opened folder is ([`handle_path`]),
    /// so the path every check uses is the path of the very directory every operation goes
    /// through: no resolution happens apart from the open.
    fn open(given: &Path) -> Result<Root, IoRefusal> {
        let absolute = std::path::absolute(given).map_err(|e| refusal("automation root", given, &e))?;
        let (dir, resolved) = open_dir_and_locate(&absolute, "automation root")?;
        Ok(Root { given: absolute, resolved, dir })
    }

    /// The rest of `path` beneath this root, if it begins with the root.
    fn strip<'p>(&self, path: &'p Path) -> Option<&'p Path> {
        path.strip_prefix(&self.resolved).ok().or_else(|| path.strip_prefix(&self.given).ok())
    }
}

/// An agent's authority: files beneath its read and write roots only (see the [module](self) docs
/// for what is refused and what each system guarantees).
pub struct ConfinedAuthority {
    read: Vec<Root>,
    write: Vec<Root>,
    /// The app's folders: no request may pass through them, however they are mounted.
    private: Arc<Vec<Private>>,
}

impl std::fmt::Debug for ConfinedAuthority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfinedAuthority").field("describe", &self.describe()).finish()
    }
}

impl ConfinedAuthority {
    /// Opens the roots. Refused without at least one read root and one write root (rule 18), past
    /// [`MAX_ROOTS`] of either, when a root is not an existing folder, and when a root and any of
    /// `private` (the app's own folders) contain one another.
    pub fn new(read_roots: &[PathBuf], write_roots: &[PathBuf], private: &[&Path]) -> Result<ConfinedAuthority, IoRefusal> {
        if read_roots.is_empty() || write_roots.is_empty() {
            return Err(IoRefusal::new(RefusalKind::Denied, "automation needs at least one read root and one write root"));
        }
        if read_roots.len() > MAX_ROOTS || write_roots.len() > MAX_ROOTS {
            return Err(IoRefusal::new(RefusalKind::Denied, format!("at most {MAX_ROOTS} read roots and {MAX_ROOTS} write roots")));
        }
        // The app's folders, opened and located through their own handles; one that cannot be
        // opened refuses the start (never skipped). Each is known by its identity, its ancestors'
        // and its descendants' (see `Private`), and by its located path.
        let private: Vec<Private> = private.iter().map(|p| Private::open(p)).collect::<Result<_, _>>()?;
        let open = |given: &PathBuf| -> Result<Root, IoRefusal> {
            let root = Root::open(given)?;
            for p in &private {
                p.check_apart(&root, given)?;
            }
            Ok(root)
        };
        let read = read_roots.iter().map(open).collect::<Result<Vec<_>, _>>()?;
        let write = write_roots.iter().map(open).collect::<Result<Vec<_>, _>>()?;
        Ok(ConfinedAuthority { read, write, private: Arc::new(private) })
    }

    /// The root `req` falls under among `roots`, and its components beneath it, each a [`Name`].
    fn locate<'a>(&'a self, mut roots: impl Iterator<Item = &'a Root>, req: &PathRequest) -> Result<(&'a Root, Vec<Name>), IoRefusal> {
        let path = Path::new(req.as_str());
        check_components(path, req)?;
        let (root, rest) = if path.is_absolute() {
            roots
                .find_map(|r| r.strip(path).map(|rest| (r, rest)))
                .ok_or_else(|| IoRefusal::new(RefusalKind::Denied, format!("{req} is outside the automation roots ({})", self.roots_text())))?
        } else {
            let first = self.write.first().ok_or_else(|| IoRefusal::new(RefusalKind::Denied, "no write root"))?;
            (first, path)
        };
        let mut names = Vec::new();
        for c in rest.components() {
            match c {
                Component::CurDir => {}
                Component::Normal(s) => names.push(Name::new(s.to_str().ok_or_else(|| not_portable(req))?)?),
                _ => return Err(not_portable(req)),
            }
        }
        if names.is_empty() {
            return Err(not_a_file(req));
        }
        Ok((root, names))
    }

    fn roots_text(&self) -> String {
        let list = |roots: &[Root]| roots.iter().map(|r| r.given.display().to_string()).collect::<Vec<_>>().join(", ");
        format!("read: {}; write: {}", list(&self.read), list(&self.write))
    }
}

/// Opens the folder at `path` (following the operator's own links, as a shell would) and returns it
/// with the path the system gives for the **opened** directory.
fn open_dir_and_locate(path: &Path, what: &str) -> Result<(Dir, PathBuf), IoRefusal> {
    let dir = Dir::open_ambient_dir(path, ambient_authority()).map_err(|e| refusal(what, path, &e))?;
    let meta = dir.dir_metadata().map_err(|e| refusal(what, path, &e))?;
    if !meta.is_dir() {
        return Err(IoRefusal::new(RefusalKind::NotFound, format!("{what} {}: not a folder", path.display())));
    }
    let at = handle_path(&dir).map_err(|e| refusal(&format!("{what}: locate the opened folder"), path, &e))?;
    if !at.is_absolute() {
        return Err(IoRefusal::new(RefusalKind::Denied, format!("{what} {}: the system gave no absolute path for it", path.display())));
    }
    Ok((dir, at))
}

/// Where an open directory is, from its handle. Linux: the kernel's link for the descriptor in
/// `/proc/self/fd` (refused when the folder was deleted). macOS and iOS: `fcntl(F_GETPATH)`.
/// Windows: `GetFinalPathNameByHandleW`, the `\\?\` form turned into a plain drive path (a share
/// is refused). Other systems: refused, as confinement there is not checked.
#[cfg(target_os = "linux")]
fn handle_path(dir: &Dir) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    let at = std::fs::read_link(format!("/proc/self/fd/{}", dir.as_raw_fd()))?;
    if at.to_str().is_none_or(|s| s.ends_with(" (deleted)")) {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "the folder was deleted or its path is not UTF-8"));
    }
    Ok(at)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn handle_path(dir: &Dir) -> std::io::Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let at = rustix::fs::getpath(dir)?;
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(at.as_bytes())))
}

#[cfg(windows)]
fn handle_path(dir: &Dir) -> std::io::Result<PathBuf> {
    let at = winx::file::get_file_path(&dir.try_clone()?.into_std_file())?;
    let text = at.to_str().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "the folder's path is not UTF-8"))?;
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => Ok(PathBuf::from(rest)),
        Some(_) => Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "automation roots on network shares are not supported")),
        None => Ok(at),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios", windows)))]
fn handle_path(_: &Dir) -> std::io::Result<PathBuf> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "automation roots are confined only on Linux, macOS and Windows"))
}

/// A directory's identity: its device and inode (Unix), or its volume serial number and file index
/// (Windows), read from an open handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Identity(pub(crate) i128, pub(crate) u64);

#[cfg(unix)]
pub(crate) fn identity_of(fd: impl std::os::fd::AsFd) -> std::io::Result<Identity> {
    let st = rustix::fs::fstat(fd)?;
    Ok(Identity(i128::from(st.st_dev), st.st_ino))
}

#[cfg(windows)]
pub(crate) fn identity_of(h: impl std::os::windows::io::AsHandle) -> std::io::Result<Identity> {
    let info = winx::winapi_util::file::information(h)?;
    Ok(Identity(i128::from(info.volume_serial_number()), info.file_index()))
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn identity_of<T>(_: T) -> std::io::Result<Identity> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no directory identity on this system"))
}

/// The most ancestors a walk climbs before it refuses (deeper than any real folder tree).
const MAX_ANCESTORS: usize = 4096;

/// The identities of `dir` and every folder above it, up to the file system's root.
#[cfg(unix)]
fn ancestors(dir: &Dir, _located: &Path) -> std::io::Result<Vec<Identity>> {
    use rustix::fs::{Mode, OFlags, openat};
    let mut out = vec![identity_of(dir)?];
    let mut here = openat(dir, ".", OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC, Mode::empty())?;
    while out.len() <= MAX_ANCESTORS {
        let up = openat(&here, "..", OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC, Mode::empty())?;
        let id = identity_of(&up)?;
        if out.last() == Some(&id) {
            return Ok(out);
        }
        out.push(id);
        here = up;
    }
    Err(std::io::Error::other("the folder is nested deeper than 4096 levels"))
}

/// The identities of `dir` and of the folders on its located path above it.
#[cfg(not(unix))]
fn ancestors(dir: &Dir, located: &Path) -> std::io::Result<Vec<Identity>> {
    let mut out = vec![identity_of(dir_handle(dir)?)?];
    for up in located.ancestors().skip(1).take(MAX_ANCESTORS) {
        let d = Dir::open_ambient_dir(up, ambient_authority())?;
        out.push(identity_of(dir_handle(&d)?)?);
    }
    Ok(out)
}

#[cfg(not(unix))]
fn dir_handle(dir: &Dir) -> std::io::Result<std::fs::File> {
    Ok(dir.try_clone()?.into_std_file())
}

#[cfg(unix)]
fn handle_identity(dir: &Dir) -> std::io::Result<Identity> {
    identity_of(dir)
}

#[cfg(not(unix))]
fn handle_identity(dir: &Dir) -> std::io::Result<Identity> {
    identity_of(dir_handle(dir)?)
}

/// The most subfolders of an app folder identified, and how deep.
const MAX_PRIVATE_DIRS: usize = 1 << 16;
const PRIVATE_DEPTH: usize = 4;

/// One of the app's private folders, as a root must stay apart from it.
struct Private {
    /// The folder, held open, to list what is in it at each request.
    dir: Dir,
    located: PathBuf,
    /// Its identity, then its ancestors'.
    ancestors: Vec<Identity>,
    /// Its subfolders' identities.
    inside: Vec<Identity>,
}

impl Private {
    fn open(path: &Path) -> Result<Private, IoRefusal> {
        let (dir, located) = open_dir_and_locate(path, "app folder")?;
        let fail = |e: std::io::Error| refusal("app folder: identify", path, &e);
        let ancestors = ancestors(&dir, &located).map_err(fail)?;
        let mut inside = Vec::new();
        let mut level = vec![dir];
        for _ in 0..PRIVATE_DEPTH {
            let mut next = Vec::new();
            for d in &level {
                for entry in d.entries().map_err(fail)? {
                    let entry = entry.map_err(fail)?;
                    if !entry.file_type().map_err(fail)?.is_dir() {
                        continue;
                    }
                    let sub = d.open_dir(entry.file_name()).map_err(fail)?;
                    inside.push(handle_identity(&sub).map_err(fail)?);
                    if inside.len() > MAX_PRIVATE_DIRS {
                        return Err(IoRefusal::new(RefusalKind::Denied, format!("app folder {}: too many folders to check the roots against", path.display())));
                    }
                    next.push(sub);
                }
            }
            level = next;
        }
        let dir = Dir::open_ambient_dir(&located, ambient_authority()).map_err(fail)?;
        Ok(Private { dir, located, ancestors, inside })
    }

    /// The identities of this folder and of every folder and file in it, now (up to
    /// [`PRIVATE_DEPTH`] levels, at most [`MAX_PRIVATE_DIRS`] entries, past which it refuses):
    /// what no request may reach, by any mount or link.
    fn identities(&self) -> std::io::Result<Vec<Identity>> {
        let mut out = vec![handle_identity(&self.dir)?];
        let mut level = vec![self.dir.try_clone()?];
        for _ in 0..PRIVATE_DEPTH {
            let mut next = Vec::new();
            for d in &level {
                for entry in d.entries()? {
                    let entry = entry?;
                    let name = entry.file_name();
                    let t = entry.file_type()?;
                    if t.is_dir() {
                        let sub = d.open_dir(&name)?;
                        out.push(handle_identity(&sub)?);
                        next.push(sub);
                    } else if t.is_file() {
                        out.push(entry_identity(d, &name)?);
                    }
                    if out.len() > MAX_PRIVATE_DIRS {
                        return Err(std::io::Error::other("the app's folder holds too many entries to check requests against"));
                    }
                }
            }
            level = next;
        }
        Ok(out)
    }

    /// Refuses `root` when it and this folder contain one another, by identity or by located path.
    fn check_apart(&self, root: &Root, given: &Path) -> Result<(), IoRefusal> {
        let overlap =
            || IoRefusal::new(RefusalKind::Denied, format!("automation root {} overlaps the app's private folder {}", given.display(), self.located.display()));
        let fail = |e: std::io::Error| refusal("automation root: identify", given, &e);
        let mine = self.ancestors.first().copied().ok_or_else(overlap)?;
        let root_id = handle_identity(&root.dir).map_err(fail)?;
        let root_ancestors = ancestors(&root.dir, &root.resolved).map_err(fail)?;
        let by_identity = root_ancestors.contains(&mine) || self.ancestors.contains(&root_id) || self.inside.contains(&root_id);
        let by_path = self.located.starts_with(&root.resolved) || root.resolved.starts_with(&self.located);
        if by_identity || by_path { Err(overlap()) } else { Ok(()) }
    }
}

/// The identity of the regular file `name` in `dir`, without following a link.
#[cfg(unix)]
fn entry_identity(dir: &Dir, name: &std::ffi::OsStr) -> std::io::Result<Identity> {
    use cap_std::fs::MetadataExt;
    let m = dir.symlink_metadata(name)?;
    Ok(Identity(i128::from(m.dev()), m.ino()))
}

#[cfg(not(unix))]
fn entry_identity(dir: &Dir, name: &std::ffi::OsStr) -> std::io::Result<Identity> {
    identity_of(dir.open(name)?.into_std())
}

/// The most symbolic links one request may pass through.
const MAX_LINKS: usize = 32;

/// A request resolved beneath its root: the folder that holds its last component, opened, and
/// that component.
struct Walked {
    dir: Dir,
    shown: PathBuf,
    last: std::ffi::OsString,
}

impl ConfinedAuthority {
    /// What no request may reach: every app folder's identity and its contents', now.
    fn forbidden(&self, req: &PathRequest) -> Result<Vec<Identity>, IoRefusal> {
        let mut out = Vec::new();
        for p in self.private.iter() {
            out.extend(p.identities().map_err(|e| refusal("check the app's folder for", Path::new(req.as_str()), &e))?);
        }
        Ok(out)
    }

    /// Resolves `names` beneath `root` **one folder at a time**: each folder is opened beneath the
    /// one before, identified on its open handle and refused if it is one of the app's folders (a
    /// mount of one beneath the root is caught here, where a check of the roots at start cannot
    /// see it); on Unix it must also be the very folder its name showed before the open (so a
    /// swap for a link cannot pass through folders that were not checked). A link is read and its
    /// target resolved the same way, component by component, never above the root (an absolute
    /// target is refused). The last component is returned unopened; with `follow_last`, a link
    /// there is resolved too (reads), else left to the caller (writes replace a link, never follow
    /// it).
    fn walk(&self, root: &Root, names: Vec<Name>, follow_last: bool, req: &PathRequest) -> Result<Walked, IoRefusal> {
        use std::collections::VecDeque;
        use std::ffi::OsString;
        let forbidden = self.forbidden(req)?;
        let shown_req = Path::new(req.as_str());
        let deny = |why: &str| IoRefusal::new(RefusalKind::Denied, format!("{req}: {why}"));
        let root_dir = root.dir.try_clone().map_err(|e| refusal("open", shown_req, &e))?;
        if forbidden.contains(&handle_identity(&root_dir).map_err(|e| refusal("open", shown_req, &e))?) {
            return Err(deny("the automation root is the app's private folder"));
        }
        let mut stack: Vec<(Dir, PathBuf)> = vec![(root_dir, root.given.clone())];
        let mut queue: VecDeque<OsString> = names.iter().map(|n| OsString::from(n.as_str())).collect();
        let mut links = 0;
        while let Some(comp) = queue.pop_front() {
            if comp == ".." {
                if stack.len() < 2 {
                    return Err(deny("a link climbs out of the automation root"));
                }
                stack.pop();
                continue;
            }
            if comp == "." || comp.is_empty() {
                continue;
            }
            let last = queue.is_empty();
            let (top, at) = stack.last().ok_or_else(|| deny("no folder"))?;
            let here = at.join(&comp);
            let meta = match top.symlink_metadata(&comp) {
                Err(e) if last && e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(refusal("open", &here, &e)),
                Ok(m) => Some(m),
            };
            match meta {
                Some(m) if m.file_type().is_symlink() && (!last || follow_last) => {
                    links += 1;
                    if links > MAX_LINKS {
                        return Err(deny("too many links"));
                    }
                    let target = top.read_link(&comp).map_err(|e| refusal("read link", &here, &e))?;
                    if target.has_root() || target.components().any(|c| matches!(c, Component::Prefix(_) | Component::RootDir)) {
                        return Err(deny("a link leads out of the automation root"));
                    }
                    let parts: Vec<OsString> = target
                        .components()
                        .map(|c| match c {
                            Component::ParentDir => OsString::from(".."),
                            other => other.as_os_str().to_os_string(),
                        })
                        .collect();
                    for part in parts.into_iter().rev() {
                        queue.push_front(part);
                    }
                }
                Some(m) if m.is_dir() && !last => {
                    let d = top.open_dir(&comp).map_err(|e| refusal("open folder", &here, &e))?;
                    let id = handle_identity(&d).map_err(|e| refusal("open folder", &here, &e))?;
                    if forbidden.contains(&id) {
                        return Err(deny("it passes through the app's private folder"));
                    }
                    same_as_seen(&m, id).then_some(()).ok_or_else(|| deny("a folder on its path changed while it was opened"))?;
                    stack.push((d, here));
                }
                Some(_) if !last => return Err(deny("a part of the path is not a folder")),
                _ => {
                    let (dir, shown) = stack.pop().ok_or_else(|| deny("no folder"))?;
                    return Ok(Walked { dir, shown, last: comp });
                }
            }
        }
        Err(not_a_file(req))
    }
}

/// Whether the folder opened has the identity its name showed before the open (Unix; Windows
/// metadata carries no identity, so there the opened folder is checked only against the app's
/// folders).
#[cfg(unix)]
fn same_as_seen(seen: &cap_std::fs::Metadata, opened: Identity) -> bool {
    use cap_std::fs::MetadataExt;
    Identity(i128::from(seen.dev()), seen.ino()) == opened
}

#[cfg(not(unix))]
fn same_as_seen(_: &cap_std::fs::Metadata, _: Identity) -> bool {
    true
}

fn not_portable(req: &PathRequest) -> IoRefusal {
    IoRefusal::new(RefusalKind::InvalidName, format!("{req}: not a path of portable file names"))
}

/// Refuses `..`, prefixes other than a drive letter, and components that are not portable names.
fn check_components(path: &Path, req: &PathRequest) -> Result<(), IoRefusal> {
    for c in path.components() {
        match c {
            Component::ParentDir => return Err(IoRefusal::new(RefusalKind::Denied, format!("{req}: `..` is not allowed under the automation roots"))),
            Component::Prefix(p) => {
                if !matches!(p.kind(), std::path::Prefix::Disk(_)) {
                    return Err(IoRefusal::new(RefusalKind::Denied, format!("{req}: device, verbatim and network paths are not allowed")));
                }
            }
            Component::RootDir | Component::CurDir => {}
            Component::Normal(s) => {
                Name::new(s.to_str().ok_or_else(|| not_portable(req))?)?;
            }
        }
    }
    Ok(())
}

impl Authority for ConfinedAuthority {
    fn describe(&self) -> AuthorityKind {
        let shown = |roots: &[Root]| roots.iter().map(|r| r.given.display().to_string()).collect();
        AuthorityKind::Confined { read_roots: shown(&self.read), write_roots: shown(&self.write) }
    }

    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        let (root, names) = self.locate(self.write.iter().chain(self.read.iter()), req)?;
        let w = self.walk(root, names, true, req)?;
        let forbidden = self.forbidden(req)?;
        open_regular(&w.dir, Path::new(&w.last), &w.shown.join(&w.last), &forbidden)
    }

    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        let (root, names) = self.locate(self.write.iter(), req)?;
        let w = self.walk(root, names, false, req)?;
        let name = Name::new(w.last.to_str().ok_or_else(|| not_portable(req))?)?;
        Ok(ReplaceTarget { dir: Box::new(ConfinedDir { dir: w.dir, shown: w.shown, private: self.private.clone() }), name })
    }
}

/// Opens the file `name` in `dir` for reading: refused unless it is a regular file before and
/// after the open, the file its name showed before the open (Unix: so a swap for a link is not
/// followed), and none of `forbidden` (a file of the app's folder mounted in a root).
fn open_regular(dir: &Dir, name: &Path, shown: &Path, forbidden: &[Identity]) -> Result<Box<dyn Source>, IoRefusal> {
    let special = || IoRefusal::new(RefusalKind::Denied, format!("open {}: not a regular file", shown.display()));
    let seen = dir.symlink_metadata(name).map_err(|e| refusal("open", shown, &e))?;
    if !seen.is_file() {
        return Err(special());
    }
    let file = dir.open(name).map_err(|e| refusal("open", shown, &e))?.into_std();
    let meta = file.metadata().map_err(|e| refusal("open", shown, &e))?;
    if !meta.is_file() {
        return Err(special());
    }
    let id = identity_of(&file).map_err(|e| refusal("open", shown, &e))?;
    if forbidden.contains(&id) {
        return Err(IoRefusal::new(RefusalKind::Denied, format!("open {}: a file of the app's private folder", shown.display())));
    }
    if !same_as_seen(&seen, id) {
        return Err(IoRefusal::new(RefusalKind::Denied, format!("open {}: the file changed while it was opened", shown.display())));
    }
    Ok(Box::new(NativeFile::new(file, shown.to_path_buf())))
}

/// How a temporary file beneath a root is made: for its owner alone, where files have modes.
#[cfg(unix)]
fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    cap_std::fs::OpenOptionsExt::mode(&mut options, crate::access::PRIVATE);
    options
}

#[cfg(not(unix))]
fn private_options() -> OpenOptions {
    OpenOptions::new()
}

/// A folder beneath an automation root, as a [`DirCap`]: every operation relative to its handle.
struct ConfinedDir {
    dir: Dir,
    /// For messages.
    shown: PathBuf,
    /// The app's folders: no file of theirs is read through this folder.
    private: Arc<Vec<Private>>,
}

impl ConfinedDir {
    fn create_exclusive(&self, name: &Name, mut options: OpenOptions) -> Result<Box<dyn Sink>, IoRefusal> {
        let shown = self.shown.join(name.as_str());
        options.write(true).create_new(true);
        let file = self.dir.open_with(name.as_str(), &options).map_err(|e| refusal("create", &shown, &e))?;
        Ok(Box::new(NativeFile::new(file.into_std(), shown)))
    }
}

impl ConfinedDir {
    fn renamed(&self, how: crate::fs::Rename, temp: &Name, name: &Name) -> std::io::Result<bool> {
        #[cfg(unix)]
        {
            crate::fs::rename_in(&self.dir, how, Path::new(temp.as_str()), Path::new(name.as_str()))
        }
        #[cfg(not(unix))]
        {
            let _ = (how, temp, name);
            Ok(false)
        }
    }
}

impl DirCap for ConfinedDir {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        let list_err = |e: &std::io::Error| refusal("list", &self.shown, e);
        let mut out = Vec::new();
        for entry in self.dir.entries().map_err(|e| list_err(&e))? {
            let entry = entry.map_err(|e| list_err(&e))?;
            let Some(name) = entry.file_name().to_str().and_then(|n| Name::new(n).ok()) else { continue };
            let t = entry.file_type().map_err(|e| list_err(&e))?;
            let kind = if t.is_file() {
                EntryKind::File
            } else if t.is_dir() {
                EntryKind::Dir
            } else {
                EntryKind::Other
            };
            out.push(Entry { name, kind });
        }
        Ok(out)
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        let shown = self.shown.join(name.as_str());
        let mut forbidden = Vec::new();
        for p in self.private.iter() {
            forbidden.extend(p.identities().map_err(|e| refusal("check the app's folder for", &shown, &e))?);
        }
        open_regular(&self.dir, Path::new(name.as_str()), &shown, &forbidden)
    }

    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        self.create_exclusive(name, OpenOptions::new())
    }

    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        self.create_exclusive(temp.as_name(), private_options())
    }

    /// As in the user's folders ([`crate::access`]), relative to this folder's handle.
    fn admit(&self, temp: &TempName, name: &Name) -> Access {
        #[cfg(unix)]
        {
            let Ok(file) = self.dir.open_with(temp.as_name().as_str(), OpenOptions::new().write(true)) else { return Access::OwnerOnly };
            let name = name.as_str();
            let old = self.dir.metadata(name).and_then(|m| if m.is_file() { self.dir.open(name) } else { Err(std::io::ErrorKind::NotFound.into()) });
            crate::access::give(&file.into_std(), old.map(cap_std::fs::File::into_std), || {
                let trial = crate::access::trial_name();
                let made = self.dir.open_with(&trial, OpenOptions::new().write(true).create_new(true))?;
                self.dir.remove_file(&trial).map(|()| made.into_std())
            })
        }
        #[cfg(not(unix))]
        {
            let _ = (temp, name);
            Access::AsBefore
        }
    }

    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, format!("append to {}: not offered under the automation roots", self.shown.join(name.as_str()).display())))
    }

    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        name.ensure_unreserved()?;
        let to = self.shown.join(name.as_str());
        self.dir.rename(temp.as_str(), &self.dir, name.as_str()).map_err(|e| refusal(&format!("rename {} to", temp), &to, &e))
    }

    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        name.ensure_unreserved()?;
        let link =
            || crate::fs::linked(crate::fs::link_free(|| self.dir.hard_link(temp.as_str(), &self.dir, name.as_str())), || self.dir.remove_file(temp.as_str()));
        let done = self.renamed(crate::fs::Rename::New, temp, name).and_then(|done| if done { Ok(true) } else { link() });
        done.map_err(|e| refusal(&format!("rename {temp} to"), &self.shown.join(name.as_str()), &e))
    }

    fn exchange(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        name.ensure_unreserved()?;
        self.renamed(crate::fs::Rename::Swap, temp, name).map_err(|e| refusal(&format!("swap {temp} with"), &self.shown.join(name.as_str()), &e))
    }

    fn take_aside(&self, name: &Name, aside: &Name) -> Result<bool, IoRefusal> {
        aside.ensure_unreserved()?;
        let (from, to) = (name.as_str(), aside.as_str());
        #[cfg(windows)]
        let protected = self.dir.metadata(from).is_ok_and(|m| m.permissions().readonly());
        #[cfg(not(windows))]
        let protected = false;
        let taken = if protected { Err(std::io::ErrorKind::PermissionDenied.into()) } else { self.renamed(crate::fs::Rename::New, name, aside) };
        let taken = taken.and_then(|done| {
            let ways = crate::fs::Aside {
                free_names: || self.dir.hard_link(from, &self.dir, to).and_then(|()| self.dir.remove_file(to)),
                claim: || self.dir.open_with(to, OpenOptions::new().write(true).create_new(true)).map(drop),
                rename: || self.dir.rename(from, &self.dir, to),
                unclaim: || self.dir.remove_file(to),
            };
            if done { Ok(true) } else { ways.take() }
        });
        taken.map_err(|e| refusal(&format!("rename {name} to"), &self.shown.join(to), &e))
    }

    fn mark(&self, name: &Name) -> Result<Option<(FileId, FileStamp)>, IoRefusal> {
        let marked = self.dir.open(name.as_str()).and_then(|file| crate::fs::mark_of(&file.into_std()));
        marked.map(Some).map_err(|e| refusal("look at", &self.shown.join(name.as_str()), &e))
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        let shown = self.shown.join(name.as_str());
        self.dir.remove_file(name.as_str()).map_err(|e| refusal("remove", &shown, &e))
    }

    /// The folder's own handle, never its path. Unix: `fsync` on the folder opened beneath its
    /// handle (a handle may be path-only, `O_PATH` on Linux, which cannot be synced). Windows:
    /// `FlushFileBuffers` needs write access, which the folder's handle lacks, so the handle is
    /// reopened for writing (`ReOpenFile`), or, where the system refuses that (Wine), the folder is
    /// opened again **beneath its own handle** (`.`, relative, never by path) for writing; if both
    /// are refused, the sync fails and says so, and the write that asked for it reports its
    /// durability as unknown, never as done.
    fn sync(&self) -> Result<(), IoRefusal> {
        #[cfg(windows)]
        {
            use cap_std::fs::OpenOptionsExt;
            use std::os::windows::io::AsHandle;
            use winx::file::{AccessMode, Flags, ShareMode};
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            let reopened = winx::file::reopen_file(
                self.dir.as_handle(),
                AccessMode::GENERIC_WRITE,
                ShareMode::FILE_SHARE_READ | ShareMode::FILE_SHARE_WRITE,
                Flags::FILE_FLAG_BACKUP_SEMANTICS,
            );
            let file = match reopened {
                Ok(f) => f,
                Err(first) => {
                    let mut options = OpenOptions::new();
                    options.read(true).write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
                    self.dir
                        .open_with(".", &options)
                        .map(cap_std::fs::File::into_std)
                        .map_err(|e| refusal(&format!("sync folder (reopening its handle for writing: {first}; opening it beneath itself)"), &self.shown, &e))?
                }
            };
            file.sync_all().map_err(|e| refusal("sync folder", &self.shown, &e))
        }
        #[cfg(not(windows))]
        {
            let mut options = OpenOptions::new();
            options.read(true);
            let dir = self.dir.open_with(".", &options).map_err(|e| refusal("sync folder", &self.shown, &e))?;
            dir.sync_all().map_err(|e| refusal("sync folder", &self.shown, &e))
        }
    }
}

/// The app's private storage: its data folder, and the recovery folders and the maps folder in it
/// (§3.5, §4.2; D161). No caller names a path here; each folder is handed out as an [`OwnedDir`].
#[derive(Clone, Debug)]
pub struct AppPrivate {
    root: PathBuf,
}

/// The environment variable that moves the app's data folder (tests, portable installs).
pub const DATA_DIR_ENV: &str = "FANTASYMAPCRAFT_DATA_DIR";

/// How long hosts let a recovery folder be before [`AppPrivate::clear_spent`] may remove it: the day a
/// clean close keeps its map's ledger, so that a ledger still in use is not even read.
pub const SPENT_SETTLED: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
/// The most recovery folders hosts have [`AppPrivate::clear_spent`] remove at a time.
pub const SPENT_CLEARED: usize = 256;

/// The folder of recovery folders inside the data folder.
const RECOVERY: &str = "recovery";
/// The maps folder inside the data folder, beside [`RECOVERY`] (D161).
const MAPS: &str = "maps";
/// The folder of kept arrangements inside the data folder.
const ARRANGEMENTS: &str = "arrangements";
/// The folder of the symbol packs a person added, inside the data folder.
const PACKS: &str = "packs";

impl AppPrivate {
    /// The data folder at `root`, created if missing.
    pub fn at(root: impl Into<PathBuf>) -> Result<AppPrivate, IoRefusal> {
        let root = root.into();
        // Absolute, so that every folder above it has a name to be synced by.
        let root = std::path::absolute(&root).map_err(|e| refusal("locate the data folder", &root, &e))?;
        durable_tree(&root.join(RECOVERY), true, &mut flush_dir)?;
        let root = std::fs::canonicalize(&root).map_err(|e| refusal("open the data folder", &root, &e))?;
        // What is kept of a map there is as private as the map may be, whose own file says who may read it.
        private(&root.join(RECOVERY))?;
        Ok(AppPrivate { root })
    }

    /// The data folder: [`DATA_DIR_ENV`] when set, else the system's place for app data
    /// (`$XDG_DATA_HOME` or `~/.local/share` on Linux, `~/Library/Application Support` on macOS,
    /// `%LOCALAPPDATA%` on Windows), created if missing.
    pub fn default_location() -> Result<AppPrivate, IoRefusal> {
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let none = || IoRefusal::new(RefusalKind::NotFound, format!("no folder for app data: set {DATA_DIR_ENV}"));
        if let Some(dir) = env(DATA_DIR_ENV) {
            return Self::at(dir);
        }
        let dir = if cfg!(windows) {
            env("LOCALAPPDATA").map(|d| d.join("FantasyMapCraft"))
        } else if cfg!(target_os = "macos") {
            env("HOME").map(|h| h.join("Library/Application Support/FantasyMapCraft"))
        } else {
            env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share"))).map(|d| d.join("fantasymapcraft"))
        };
        Self::at(dir.ok_or_else(none)?)
    }

    /// The data folder, resolved: what a confined authority must stay out of.
    pub fn path(&self) -> &Path {
        &self.root
    }

    pub fn describe(&self) -> AuthorityKind {
        AuthorityKind::AppPrivate
    }

    /// The recovery folder `name` (a map's id), created if missing: owned by the app, and by nobody else to be looked into ([`private`]).
    pub fn recovery(&self, name: &Name) -> Result<OwnedDir, IoRefusal> {
        let folder = owned(&self.root.join(RECOVERY), name.as_str(), true, "create recovery folder")?;
        private(&self.root.join(RECOVERY).join(name.as_str()))?;
        Ok(folder)
    }

    /// The maps folder, "your maps folder" (D161), beside the recovery folders and created if
    /// missing: where the editor keeps the maps it names itself. Inside the data folder, so out of
    /// an automation's roots like the rest of it.
    pub fn maps(&self) -> Result<OwnedDir, IoRefusal> {
        owned(&self.root, MAPS, false, "create the maps folder")
    }

    /// The folder of the arrangements a person keeps, created if missing.
    pub fn arrangements(&self) -> Result<OwnedDir, IoRefusal> {
        owned(&self.root, ARRANGEMENTS, false, "create the folder of arrangements")
    }

    /// The folder of the symbol packs a person added, created if missing. Inside the data folder, so out of an automation's roots.
    pub fn packs(&self) -> Result<OwnedDir, IoRefusal> {
        owned(&self.root, PACKS, false, "create the folder of symbol packs")
    }

    /// Desktop-only recent-map storage beside `maps/` and `recovery/`. Automation never
    /// receives this capability.
    pub fn recent_maps(&self) -> Result<RecentMaps, IoRefusal> {
        Ok(RecentMaps::new(OwnedDir::new(Box::new(NativeDir::open(&self.root)?))))
    }

    /// Removes recovery folders that keep nothing any more, at most `most` of them, and says how
    /// many it removed. `spent` tells whether a folder is one: it is asked again under the folder's
    /// lock `lock`, so a folder someone has open is left. One whose contents changed less than
    /// `settled` ago is left too, as it may be about to be locked for the first time.
    /// What cannot be removed stays for the next time.
    pub fn clear_spent(&self, lock: &Name, spent: &dyn Fn(&dyn DirCap) -> bool, settled: std::time::Duration, most: usize) -> Result<usize, IoRefusal> {
        let root = self.root.join(RECOVERY);
        let mut cleared = 0;
        for entry in NativeDir::open(&root)?.list()? {
            if cleared == most {
                break;
            }
            if entry.kind == EntryKind::Dir && clear_folder(&root.join(entry.name.as_str()), lock, spent, settled) {
                cleared += 1;
            }
        }
        Ok(cleared)
    }

    /// The recovery folders that hold a map (a journal `HEAD`), by name.
    pub fn recoverable(&self) -> Result<Vec<Name>, IoRefusal> {
        self.recovery_scan().map(|scan| scan.maps)
    }

    /// The recovery folders that hold a map, and those that cannot be looked into, each with its reason. One that goes meanwhile,
    /// as another window clears it, is in neither.
    pub fn recovery_scan(&self) -> Result<RecoveryScan, IoRefusal> {
        let all = NativeDir::open(self.root.join(RECOVERY))?;
        scan_recovery(all.list()?, &mut |name| {
            NativeDir::open(self.root.join(RECOVERY).join(name.as_str()))?.list().map(|entries| entries.iter().any(|entry| entry.name.as_str() == "HEAD"))
        })
    }
}

/// [`AppPrivate::clear_spent`] for the folder at `path`: whether it is gone. No step is synced: a
/// folder a power cut brings back is cleared again.
fn clear_folder(path: &Path, lock: &Name, spent: &dyn Fn(&dyn DirCap) -> bool, settled: std::time::Duration) -> bool {
    let quiet = || std::fs::metadata(path).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|d| d >= settled));
    let Ok(dir) = NativeDir::open(path) else { return false };
    if !quiet() || !spent(&dir) {
        return false;
    }
    let Ok(held) = dir.try_lock(lock) else { return false };
    if !spent(&dir) {
        return false;
    }
    let Ok(files) = dir.list() else { return false };
    for file in files.iter().filter(|f| f.kind == EntryKind::File && f.name != *lock) {
        if dir.remove(&file.name).is_err() {
            return false;
        }
    }
    // Elsewhere the lock's file goes while it is held, so whoever opened it finds it gone; Windows
    // removes it only when nobody has it open, this holder included.
    if cfg!(windows) {
        drop(held);
        if dir.remove(lock).is_err() {
            return false;
        }
    } else if dir.remove(lock).is_err() {
        return false;
    } else {
        drop(held);
    }
    // Refused when someone has put a file there since.
    std::fs::remove_dir(path).is_ok()
}

fn make_dir(path: &Path, private: bool) -> std::io::Result<()> {
    let mut how = std::fs::DirBuilder::new();
    #[cfg(unix)]
    if private {
        std::os::unix::fs::DirBuilderExt::mode(&mut how, PRIVATE_DIR);
    }
    #[cfg(not(unix))]
    let _ = (private, &mut how);
    how.create(path)
}

/// What a recovery folder lets its owner do, and nobody else.
#[cfg(unix)]
const PRIVATE_DIR: u32 = 0o700;

/// Sees to it that the recovery folder at `path` is this account's and closed to others, whoever made it: what is kept of a map there is
/// for whoever may open the map alone. The folder is opened once, and looked at and changed through that, so it is the one its path
/// leads to whatever links are on the way.
///
/// One that belongs to another account is refused, and so is one that cannot be closed. But a drive that keeps no rights (FAT and
/// the like, which gives every file one owner and one mode) is used as it is: work that is lost is worse than work that others of
/// this computer can read. It is told by a folder made in it for the trial, which goes again.
#[cfg(unix)]
fn private(path: &Path) -> Result<(), IoRefusal> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = std::fs::File::open(path).map_err(|e| refusal("open the recovery folder", path, &e))?;
    let look = || dir.metadata().map(|m| (m.uid(), m.mode()));
    let close = || dir.set_permissions(std::fs::Permissions::from_mode(PRIVATE_DIR));
    let me = rustix::process::geteuid().as_raw();
    let keeps_rights = || {
        let trial = crate::access::trial_name();
        rustix::fs::mkdirat(&dir, &trial, rustix::fs::Mode::RWXU)?;
        let made = rustix::fs::statat(&dir, &trial, rustix::fs::AtFlags::SYMLINK_NOFOLLOW);
        rustix::fs::unlinkat(&dir, &trial, rustix::fs::AtFlags::REMOVEDIR)?;
        let made = made?;
        let others = rustix::fs::Mode::RWXG | rustix::fs::Mode::RWXO;
        Ok(made.st_uid == me && !rustix::fs::Mode::from_raw_mode(made.st_mode).intersects(others))
    };
    closed_to_others(me, look, close, keeps_rights).map_err(|e| refusal("keep what is unsaved private in", path, &e))
}

/// Windows gives a folder in a person's own data folder the rights of that one.
#[cfg(not(unix))]
fn private(_: &Path) -> Result<(), IoRefusal> {
    Ok(())
}

/// The rights of a mode that are not its owner's.
#[cfg(unix)]
const NOT_OWNER: u32 = 0o077;

/// [`private`], by the owner and mode that `look` tells of the folder, `close`, which takes others' rights to it away, and whether its drive
/// `keeps_rights`.
#[cfg(unix)]
fn closed_to_others(
    me: u32,
    look: impl Fn() -> std::io::Result<(u32, u32)>,
    close: impl FnOnce() -> std::io::Result<()>,
    keeps_rights: impl FnOnce() -> std::io::Result<bool>,
) -> std::io::Result<()> {
    let is_closed = || look().map(|(owner, mode)| owner == me && mode & NOT_OWNER == 0);
    if is_closed()? {
        return Ok(());
    }
    let denied = |why: &str| std::io::Error::new(std::io::ErrorKind::PermissionDenied, why.to_owned());
    if look()?.0 != me {
        // Nor could anything be made in it by us, as a rule.
        return if keeps_rights().unwrap_or(true) { Err(denied("it belongs to another account of this computer")) } else { Ok(()) };
    }
    let closed = close();
    if is_closed()? || !keeps_rights()? {
        return Ok(());
    }
    Err(closed.err().unwrap_or_else(|| denied("others may still open it")))
}

/// The folder `name` in `parent`, created if missing and its name durable, `private` or not ([`durable_tree`]), as a folder the app owns.
fn owned(parent: &Path, name: &str, private: bool, what: &str) -> Result<OwnedDir, IoRefusal> {
    let path = parent.join(name);
    durable_tree(&path, private, &mut flush_dir).map_err(|e| IoRefusal::new(e.kind(), format!("{what}: {e}")))?;
    Ok(OwnedDir::new(Box::new(NativeDir::open(path)?)))
}

/// Makes the folder at the absolute `path` and those above it that are missing, each one's name made durable by `sync` of the
/// folder it is in before the next is made: a power cut afterwards takes none of them away.
///
/// A folder whose name could not be made durable is removed again and the failure returned, so that the next try begins with it
/// once more. One that a kill left between the two steps is there at the next start: so the name of the deepest folder that
/// exists is synced too, each time. That one may also be a folder somebody else made (a home folder, a drive's), above which we may
/// have no right to write, or to look: where we cannot sync ([`not_ours`]), we did not make a folder either, and go on.
///
/// With `private` the folder at `path` itself is made for its owner alone, not closed to others afterwards (Unix).
fn durable_tree(path: &Path, private: bool, sync: &mut dyn FnMut(&Path) -> std::io::Result<()>) -> Result<(), IoRefusal> {
    let mut missing = Vec::new();
    let mut there = path;
    loop {
        match std::fs::metadata(there) {
            Ok(meta) if meta.is_dir() => break,
            Ok(_) => return Err(IoRefusal::new(RefusalKind::Denied, format!("create folder {}: a file has that name", there.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing.push(there);
                there = there.parent().ok_or_else(|| refusal("create folder", there, &e))?;
            }
            Err(e) => return Err(refusal("create folder", there, &e)),
        }
    }
    if let Some(parent) = there.parent()
        && let Err(e) = sync(parent)
        && !not_ours(&e)
    {
        return Err(refusal("sync folder", parent, &e));
    }
    for folder in missing.into_iter().rev() {
        let made = match make_dir(folder, private && folder == path) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(refusal("create folder", folder, &e)),
        };
        if let Some(parent) = folder.parent()
            && let Err(e) = sync(parent)
        {
            if made {
                // Only while it is empty; the error that matters is the one above.
                let _ = std::fs::remove_dir(folder);
            }
            return Err(refusal("create folder", folder, &e));
        }
    }
    Ok(())
}

/// Whether a folder refused to be synced for what it is, not for a failure of its disk: no right to it, a read-only file system, or
/// one that syncs no folders.
fn not_ours(e: &std::io::Error) -> bool {
    use std::io::ErrorKind as K;
    /// Windows' `ERROR_INVALID_FUNCTION`: not offered by this file system.
    const INVALID_FUNCTION: i32 = 1;
    matches!(e.kind(), K::PermissionDenied | K::ReadOnlyFilesystem | K::InvalidInput | K::Unsupported)
        || cfg!(windows) && e.raw_os_error() == Some(INVALID_FUNCTION)
}

fn scan_recovery(entries: Vec<Entry>, inspect: &mut dyn FnMut(&Name) -> Result<bool, IoRefusal>) -> Result<RecoveryScan, IoRefusal> {
    let mut scan = RecoveryScan::default();
    for entry in entries {
        if entry.kind != EntryKind::Dir {
            continue;
        }
        match inspect(&entry.name) {
            Ok(true) => scan.maps.push(entry.name),
            Ok(false) => {}
            Err(e) if e.kind() == RefusalKind::NotFound => {}
            Err(e) => scan.unavailable.push((entry.name, e)),
        }
    }
    scan.maps.sort();
    Ok(scan)
}

#[cfg(test)]
mod recovery_scan_tests {
    use super::*;

    #[test]
    fn an_unreadable_or_disappearing_folder_does_not_hide_other_recovery_maps() {
        let entries = ["denied", "gone", "healthy", "spent"].into_iter().map(|name| Entry { name: Name::new(name).unwrap(), kind: EntryKind::Dir }).collect();
        let scan = scan_recovery(entries, &mut |name| match name.as_str() {
            "denied" => Err(IoRefusal::new(RefusalKind::Denied, "permission denied")),
            "gone" => Err(IoRefusal::new(RefusalKind::NotFound, "removed meanwhile")),
            "healthy" => Ok(true),
            _ => Ok(false),
        })
        .expect("one bad folder must not abort recovery discovery");
        assert_eq!(scan.maps, vec![Name::new("healthy").unwrap()]);
        assert_eq!(scan.unavailable.len(), 1);
        assert_eq!(scan.unavailable[0].0.as_str(), "denied");
        assert!(scan.unavailable[0].1.detail().contains("permission denied"));
    }
}

#[cfg(test)]
mod durability_tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::io::{Error, ErrorKind};

    /// The entries of `parent` by now: what a sync of it makes durable, as memfs has it.
    fn synced(durable: &mut BTreeSet<PathBuf>, parent: &Path) -> std::io::Result<()> {
        durable.extend(std::fs::read_dir(parent)?.map(|entry| entry.unwrap().path()));
        Ok(())
    }

    fn fresh(test: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("fmc-tree-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn a_recovery_tree_is_durable_from_its_first_folder_even_after_a_failed_try() {
        let mut failed = 0;
        for fault in 0..8 {
            let root = fresh("durable");
            let leaf = root.join("data/recovery/map");
            let (mut durable, mut step) = (BTreeSet::new(), 0);
            let first = durable_tree(&leaf, true, &mut |parent| {
                step += 1;
                if step == fault { Err(Error::other("the disk failed")) } else { synced(&mut durable, parent) }
            });
            if first.is_err() {
                failed += 1;
                durable_tree(&leaf, true, &mut |parent| synced(&mut durable, parent)).unwrap();
            }
            for path in [&root, &root.join("data"), &root.join("data/recovery"), &leaf] {
                assert!(durable.contains(path), "a power loss would take {path:?} away, fault {fault}");
            }
            std::fs::remove_dir_all(root).unwrap();
        }
        assert!(failed > 1, "the faults met several of its steps");
    }

    /// A folder that is there may be in one we have no right to, as a home folder is: that stops nothing. A new one whose name
    /// cannot be made durable is refused, whatever the reason, and is not left behind to be taken for a durable one.
    #[test]
    fn only_a_folder_we_make_has_to_be_synced_by_us() {
        let root = fresh("rights");
        std::fs::create_dir(&root).unwrap();
        for kind in [ErrorKind::PermissionDenied, ErrorKind::InvalidInput, ErrorKind::ReadOnlyFilesystem] {
            let above = root.parent().unwrap();
            let mut refuse_above = |parent: &Path| if parent == above { Err(Error::from(kind)) } else { Ok(()) };
            durable_tree(&root.join("data"), false, &mut refuse_above).unwrap();
            std::fs::remove_dir(root.join("data")).unwrap();
            let refused = durable_tree(&root.join("data"), false, &mut |parent| if parent == above { Ok(()) } else { Err(Error::from(kind)) });
            assert!(refused.is_err() && !root.join("data").exists(), "{kind:?}: {refused:?}");
        }
        assert!(durable_tree(&root, false, &mut |_| Err(Error::other("the disk failed"))).is_err(), "a disk that fails is no missing right");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(unix)]
#[cfg(test)]
mod private_tests {
    use super::*;
    use std::cell::Cell;
    use std::io::Error;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// The recovery folder and each map's in it are closed to others from the moment they are there, and one that was open is closed, also
    /// where the data folder is reached by a link.
    #[test]
    fn recovery_folders_are_private_from_the_start() {
        let root = std::env::temp_dir().join(format!("fmc-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("real")).unwrap();
        let leaf = root.join("real/made");
        let mut seen = None;
        durable_tree(&leaf, true, &mut |_| {
            // Right after it was made, before anything else is done to it.
            seen = seen.or_else(|| leaf.exists().then(|| mode(&leaf)));
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, Some(0o700));

        std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
        let map = Name::new("map").unwrap();
        std::fs::create_dir_all(root.join("real/recovery/map")).unwrap();
        for open in ["real/recovery", "real/recovery/map"] {
            std::fs::set_permissions(root.join(open), PermissionsExt::from_mode(0o755)).unwrap();
        }
        let app = AppPrivate::at(root.join("link")).unwrap();
        app.recovery(&map).unwrap();
        app.recovery(&Name::new("new").unwrap()).unwrap();
        for closed in ["real/recovery", "real/recovery/map", "real/recovery/new"] {
            assert_eq!(mode(&root.join(closed)), 0o700, "{closed}");
        }
        assert_eq!(std::fs::read_dir(root.join("real/recovery")).unwrap().count(), 2, "and nothing is left of the look");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A folder of another account's is not used, nor one that stays open to others, where the drive keeps rights; where it keeps none,
    /// recovery goes on.
    #[test]
    fn a_folder_that_cannot_be_private_is_used_only_on_a_drive_that_keeps_no_rights() {
        let (me, other) = (1000, 1001);
        for (owner, closes) in [(other, true), (me, false)] {
            for keeps_rights in [true, false] {
                let of = Cell::new((owner, 0o755));
                let close = || {
                    if !closes {
                        return Err(Error::other("not here"));
                    }
                    of.set((owner, 0o700));
                    Ok(())
                };
                let used = closed_to_others(me, || Ok(of.get()), close, || Ok(keeps_rights));
                assert_eq!(used.is_ok(), !keeps_rights, "owner {owner}, keeps rights: {keeps_rights}, {used:?}");
            }
        }
        // The root of the file system is not ours, unless this is run by whom it belongs to.
        if rustix::process::geteuid().as_raw() != 0 {
            let refused = private(Path::new("/")).unwrap_err();
            assert!(refused.kind() == RefusalKind::Denied && refused.detail().contains("another account"), "{refused}");
        }
    }
}
