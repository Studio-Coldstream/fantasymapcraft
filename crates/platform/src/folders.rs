//! Whole folders, for the program that replaces itself: one put in another's place in a single step, its name made durable, and how much room there is.

use std::io::Result;
use std::path::Path;

/// `one` and `other`, two folders in one folder, take each other's name in one step, so at every moment each name is one of them, whole.
/// `Ok(false)`, nothing done, where the system or the file system has no such step.
pub fn swap(one: &Path, other: &Path) -> Result<bool> {
    crate::fs::renamed(crate::fs::Rename::Swap, one, other)
}

/// Makes the names in `folder` durable: those made, given and taken before this.
pub fn sync(folder: &Path) -> Result<()> {
    crate::fs::flush_dir(folder)
}

/// How many bytes a person may still write where `folder` is; `None` where that is not asked.
pub fn room(folder: &Path) -> Result<Option<u64>> {
    #[cfg(unix)]
    {
        let room = rustix::fs::statvfs(folder)?;
        Ok(Some(room.f_bavail.saturating_mul(room.f_frsize)))
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        Ok(None)
    }
}

/// Whether this program may add and take names in `folder`. Only a clear no counts.
pub fn may_change(folder: &Path) -> bool {
    #[cfg(unix)]
    {
        use rustix::fs::Access;
        use rustix::io::Errno;
        !matches!(rustix::fs::access(folder, Access::WRITE_OK | Access::EXEC_OK), Err(Errno::ACCESS | Errno::PERM | Errno::ROFS))
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        true
    }
}
