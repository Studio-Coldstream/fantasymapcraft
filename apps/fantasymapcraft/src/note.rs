//! What the next start is told of a session that ended because no window came back (#323): a file in the app's data folder, written when a
//! recovery begins and taken away when its window opens. So it is there however the program ends in between, also by the driver.
//!
//! The program holds the file's lock while it recovers, which goes with the program: another one started meanwhile leaves the file alone.

use std::fs::{File, TryLockError};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use fantasymapcraft_ui_egui::lost::NoWindow;

const NAME: &str = "no-window";

/// The note of a recovery under way.
pub struct Note {
    path: PathBuf,
    file: File,
}

impl Note {
    /// Notes in the folder `data` what becomes of the map should the program end now; `None` where it cannot, or where another program notes the same.
    pub fn write(data: &Path, map: NoWindow) -> Option<Note> {
        let path = data.join(NAME);
        let mut file = File::options().create(true).truncate(false).write(true).open(&path).ok()?;
        file.try_lock().ok()?;
        file.set_len(0).and_then(|()| file.write_all(map.id().as_bytes())).and_then(|()| file.sync_all()).ok()?;
        Some(Note { path, file })
    }

    /// The window is back.
    pub fn take_back(self) {
        // Taken away while it is held, so nobody finds it in between.
        if std::fs::remove_file(&self.path).is_err() {
            // Where a file that is open cannot be, it says nothing any more.
            let _ = self.file.set_len(0);
        }
    }
}

/// What the last session's note in `data` says, once.
pub fn left(data: &Path) -> Option<NoWindow> {
    let path = data.join(NAME);
    let mut file = File::open(&path).ok()?;
    match file.try_lock() {
        Ok(()) => {}
        // A program that is recovering now.
        Err(TryLockError::WouldBlock) => return None,
        // No locks in this folder: the note is read all the same.
        Err(TryLockError::Error(_)) => {}
    }
    let mut said = String::new();
    let read = (&mut file).take(64).read_to_string(&mut said);
    drop(file);
    let _ = std::fs::remove_file(&path);
    read.ok().and_then(|_| NoWindow::of(&said))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_that_ended_without_its_window_is_told_of_once() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(left(data.path()), None);

        let note = Note::write(data.path(), NoWindow::Kept).unwrap();
        assert_eq!(left(data.path()), None, "it is recovering, and has not ended");
        // Its window is back.
        note.take_back();
        assert_eq!(left(data.path()), None);

        // It ends in the middle of it.
        drop(Note::write(data.path(), NoWindow::Kept).unwrap());
        assert_eq!(left(data.path()), Some(NoWindow::Kept));
        assert_eq!(left(data.path()), None, "said already");
    }

    #[test]
    fn a_note_that_nobody_wrote_so_says_nothing() {
        let data = tempfile::tempdir().unwrap();
        for words in [&b""[..], b"\xff\xfe", b"something else", &[b'k'; 100_000]] {
            std::fs::write(data.path().join(NAME), words).unwrap();
            assert_eq!(left(data.path()), None);
        }
    }
}
