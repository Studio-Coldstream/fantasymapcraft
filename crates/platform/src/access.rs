//! Who may read a file that is written anew (Unix): an atomic write puts another file in the place of the one there, which would
//! have the rights any new file gets, so a map somebody had closed to others would be open to them after a save.
//!
//! The temporary file is made for its owner alone ([`PRIVATE`]) and stays so while it is written. Then, before it takes the name,
//! [`give`] gives it what the file of that name has: its group, its mode and, on Linux, its access control list. Where the group
//! cannot be kept (a group its owner is not in), or a list cannot be copied, or one from the folder not taken away, the file stays its
//! owner's alone, which is told ([`Access::OwnerOnly`]): what the mode says of everybody may be what a list, or the group,
//! denied somebody. A new name gets what any program's new file gets in that folder, by the umask
//! and the folder's own defaults: an empty file is made and looked at to know that, as nothing safe tells it otherwise.
//!
//! **Not carried over:** the owner (a file of somebody else's becomes the writer's), macOS' access control lists and those of
//! NFS 4, other extended attributes (tags, labels), flags. On Windows a file written anew has what its folder gives.

use std::fs::{File, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt, fchown};
use std::sync::atomic::{AtomicU64, Ordering};

use fantasymapcraft_base::io::{Access, TEMP_SUFFIX};

/// The mode a temporary file is made with.
pub(crate) const PRIVATE: u32 = 0o600;

/// What may be done with a file and by whom: not its set-id bits, which no document has.
const RIGHTS: u32 = 0o777;
/// What of them is not the owner's.
const NOT_OWNER: u32 = 0o077;

/// A name for an empty file that is made only to see what a new file gets.
pub(crate) fn trial_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(".new.{}.{}{TEMP_SUFFIX}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Gives the finished `temp` the rights of `old`, the file whose place it takes, or, where none is there, those of a new file, which
/// `trial` makes and removes. All of them, or none but the owner's.
pub(crate) fn give(temp: &File, old: io::Result<File>, trial: impl FnOnce() -> io::Result<File>) -> Access {
    let given = match &old {
        Ok(old) => like(temp, old, |temp, group| fchown(temp, None, Some(group)), lists::copy),
        Err(e) if e.kind() == io::ErrorKind::NotFound => trial().and_then(|new| set_mode(temp, new.metadata()?.mode())),
        Err(e) => Err(e.kind().into()),
    };
    if given.is_ok() {
        return Access::AsBefore;
    }
    // As it was made, whatever was done to it since. With no rights for its group, a list it has from its folder allows nobody anything.
    let _ = set_mode(temp, PRIVATE);
    // Nobody lost a right who had one.
    if old.and_then(|old| old.metadata()).is_ok_and(|was| was.mode() & NOT_OWNER == 0) { Access::AsBefore } else { Access::OwnerOnly }
}

fn set_mode(file: &File, mode: u32) -> io::Result<()> {
    if file.metadata()?.mode() & RIGHTS == mode & RIGHTS { Ok(()) } else { file.set_permissions(Permissions::from_mode(mode & RIGHTS)) }
}

/// Gives `temp` the group of `old` by `regroup`, its access control list by `copy`, which says whether it has one, and its mode.
fn like(temp: &File, old: &File, regroup: impl Fn(&File, u32) -> io::Result<()>, copy: impl Fn(&File, &File) -> io::Result<bool>) -> io::Result<()> {
    let (now, was) = (temp.metadata()?, old.metadata()?);
    // The group first: changing it may take rights away again.
    if now.gid() != was.gid() {
        regroup(temp, was.gid())?;
    }
    // The mode goes with the list.
    if copy(old, temp)? { Ok(()) } else { set_mode(temp, was.mode()) }
}

/// POSIX access control lists, which Linux keeps in an extended attribute.
#[cfg(any(target_os = "linux", target_os = "android"))]
mod lists {
    use rustix::fs::{XattrFlags, fgetxattr, fremovexattr, fsetxattr};
    use rustix::io::Errno;
    use std::fs::File;
    use std::io;

    const LIST: &str = "system.posix_acl_access";
    /// The longest an extended attribute may be.
    const MOST: usize = 64 << 10;

    /// Gives `to` the list of `from`: whether there is one. Where there is none, one that `to` has from its folder goes: it would let in whom `from` did not.
    pub(super) fn copy(from: &File, to: &File) -> io::Result<bool> {
        let mut list = vec![0u8; MOST];
        match fgetxattr(from, LIST, list.as_mut_slice()) {
            Ok(n) => {
                fsetxattr(to, LIST, list.get(..n).unwrap_or_default(), XattrFlags::empty())?;
                Ok(true)
            }
            Err(Errno::NODATA | Errno::OPNOTSUPP | Errno::NOSYS) => {
                drop_list(to)?;
                Ok(false)
            }
            Err(e) => Err(e.into()),
        }
    }

    fn drop_list(file: &File) -> io::Result<()> {
        match fremovexattr(file, LIST) {
            Ok(()) | Err(Errno::NODATA | Errno::OPNOTSUPP | Errno::NOSYS) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

/// Elsewhere the lists there are stand beside the mode, not in it.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod lists {
    pub(super) fn copy(_: &std::fs::File, _: &std::fs::File) -> std::io::Result<bool> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the group or the list of the old file cannot be given to the new one, what its mode says of the others is not taken for the
    /// answer: they may be the very ones that were denied. The file is its owner's alone, and that is told.
    #[test]
    fn rights_that_cannot_be_kept_whole_leave_the_file_to_its_owner() {
        let dir = std::env::temp_dir().join(format!("fmc-access-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let make = |name: &str, mode| {
            let file = File::create(dir.join(name)).unwrap();
            file.set_permissions(Permissions::from_mode(mode)).unwrap();
            file
        };
        let failed = || io::Error::other("no room for it");
        for mode in [0o604, 0o644, 0o664] {
            let (old, temp) = (make("old", mode), make("temp", PRIVATE));
            assert!(like(&temp, &old, |_, _| Ok(()), |_, _| Err(failed())).is_err());
            assert_eq!(temp.metadata().unwrap().mode() & RIGHTS, PRIVATE, "over {mode:o}, its list not copied");
            assert!(like(&temp, &old, |_, _| Ok(()), |_, _| Ok(false)).is_ok());
            assert_eq!(temp.metadata().unwrap().mode() & RIGHTS, mode, "over {mode:o}, which has no list");
        }
        // A file that cannot be opened keeps to itself whom it lets in.
        let temp = make("temp", 0o644);
        assert_eq!(give(&temp, Err(io::ErrorKind::PermissionDenied.into()), || Err(failed())), Access::OwnerOnly);
        assert_eq!(temp.metadata().unwrap().mode() & RIGHTS, PRIVATE);
        // Nor is a new file open where it cannot be told how open one is.
        let temp = make("temp", 0o644);
        assert_eq!(give(&temp, Err(io::ErrorKind::NotFound.into()), || Err(failed())), Access::OwnerOnly);
        assert_eq!(temp.metadata().unwrap().mode() & RIGHTS, PRIVATE);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
