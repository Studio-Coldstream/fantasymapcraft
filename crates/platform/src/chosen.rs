//! A folder a person chose, whose contents may be another's: what is opened in it is a file in it, whatever its links say, and opening never waits.
//!
//! Beneath the folder's own handle, by `cap-std`: a link, or on Windows a junction, that leads out of the folder is refused, as it is for the automation roots
//! (`authority`). Whether it is a file is asked of what was opened, not of its name before, so nothing put in its place meanwhile is read as one.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use fantasymapcraft_base::io::Name;

/// A folder a person chose.
pub struct Chosen(Dir);

impl Chosen {
    /// The folder at `path`, which the person named: a link there is followed.
    pub fn folder(path: &Path) -> Result<Chosen> {
        Dir::open_ambient_dir(path, ambient_authority()).map(Chosen)
    }

    /// The names in it, one after another as the system tells them, however many there are.
    pub fn names(&self) -> Result<impl Iterator<Item = Result<OsString>>> {
        Ok(self.0.entries()?.map(|entry| entry.map(|e| e.file_name())))
    }

    /// The file `path` names below it: its folders, then itself.
    pub fn file(&self, path: &[Name]) -> Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        // A pipe has no writer, perhaps for ever.
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::custom_flags(&mut options, NO_WAIT);
        let path: PathBuf = path.iter().map(Name::as_str).collect();
        match self.0.open_with(&path, &options) {
            Ok(file) => regular(file.into_std()),
            Err(e) => Err(refused(e, || self.0.metadata(&path).is_ok_and(|m| m.is_dir()))),
        }
    }
}

/// The file at `path`, which the person named itself.
pub fn file(path: &Path) -> Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, NO_WAIT);
    match options.open(path) {
        Ok(file) => regular(file),
        Err(e) => Err(refused(e, || path.is_dir())),
    }
}

#[cfg(unix)]
const NO_WAIT: i32 = rustix::fs::OFlags::NONBLOCK.bits().cast_signed();

fn regular(file: File) -> Result<File> {
    if file.metadata()?.is_file() { Ok(file) } else { Err(no_file()) }
}

/// Why nothing was opened. Windows opens no folder as a file and says that access is denied, elsewhere it is opened and seen to be none: the same is said of both.
fn refused(e: Error, is_folder: impl FnOnce() -> bool) -> Error {
    if e.kind() == ErrorKind::PermissionDenied && is_folder() { no_file() } else { e }
}

fn no_file() -> Error {
    Error::new(ErrorKind::InvalidInput, "it is not a file")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Links are followed within the folder and not out of it, and a pipe is no file: opening one does not wait for somebody to write into it.
    #[test]
    fn nothing_out_of_the_folder_is_opened_and_nothing_waits() {
        let all = std::env::temp_dir().join(format!("chosen-{:x}", u128::from_le_bytes(crate::maps::session_nonce())));
        let folder = all.join("folder");
        std::fs::create_dir_all(folder.join("in")).unwrap();
        std::fs::write(all.join("secret"), "s").unwrap();
        std::fs::write(folder.join("in/file"), "f").unwrap();
        for (to, link) in [("../secret", "up"), ("in/file", "within"), ("..", "above")] {
            std::os::unix::fs::symlink(to, folder.join(link)).unwrap();
        }
        std::os::unix::fs::symlink(all.join("secret"), folder.join("whole")).unwrap();
        let pipe = std::process::Command::new("mkfifo").arg(folder.join("pipe")).status().unwrap();
        assert!(pipe.success());
        let chosen = Chosen::folder(&folder).unwrap();
        let open = |path: &str| chosen.file(&path.split('/').map(|p| Name::new(p).unwrap()).collect::<Vec<_>>());
        assert!(open("in/file").is_ok() && open("within").is_ok());
        for out in ["up", "above/secret", "whole", "pipe", "in"] {
            assert!(open(out).is_err(), "{out}");
        }
        assert!(file(&folder.join("pipe")).is_err() && file(&folder.join("up")).is_ok(), "what the person names themself is theirs");
        assert_eq!(chosen.names().unwrap().count(), 6);
        std::fs::remove_dir_all(&all).unwrap();
    }
}
