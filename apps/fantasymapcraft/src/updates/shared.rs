//! What all windows of a person share in `updates/`: what is remembered of looking, one update at a time, and what the last one left.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::time::Duration;

use craft_update::paths::write_atomic;
use fantasymapcraft_ui_egui::Kept;

const KEPT: &str = "kept.json";
/// Held while [`KEPT`] is read and written anew, a moment.
const KEPT_LOCK: &str = "kept.lock";
/// Held from the fetching of a version to its end.
#[cfg(target_os = "linux")]
const UPDATE_LOCK: &str = "update.lock";
/// The version an update put in place, for its first start.
const DONE: &str = "installed.txt";
/// The map that was open.
pub const REOPEN: &str = "reopen.txt";

/// A lock that is held. It is let go of explicitly: a program that is just being started has the open file too, for a moment.
pub struct Held(File);

impl Held {
    /// `None` while another has it. The system lets go of it with the program, however that ends.
    pub fn of(file: File) -> std::io::Result<Option<Held>> {
        match file.try_lock() {
            Ok(()) => Ok(Some(Held(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // It goes with the file otherwise.
        let _ = self.0.unlock();
    }
}

/// The file `name` in `dir`, locked, or `None` while another window has it.
fn lock(dir: &Path, name: &str) -> Result<Option<Held>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(name);
    let file = OpenOptions::new().write(true).create(true).truncate(false).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Held::of(file).map_err(|e| format!("{}: {e}", path.display()))
}

/// The right to update, which one window has at a time.
#[cfg(target_os = "linux")]
pub fn updating(dir: &Path) -> Result<Option<Held>, String> {
    lock(dir, UPDATE_LOCK)
}

pub fn kept(dir: &Path) -> Kept {
    let read = std::fs::read(dir.join(KEPT)).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    let of = |v: serde_json::Value| Kept {
        told: v["told"].as_bool().unwrap_or(false),
        noted_ms: v["noted_ms"].as_i64(),
        looked_ms: v["looked_ms"].as_i64(),
        ahead_ms: v["ahead_ms"].as_i64(),
    };
    read.map(of).unwrap_or_default()
}

/// The file `name` in `dir`, locked, once another window lets go of it, for which it waits half a second.
pub fn wait(dir: &Path, name: &str) -> Result<Held, String> {
    for _ in 0..50 {
        if let Some(held) = lock(dir, name)? {
            return Ok(held);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err("another window does not let go of it".to_owned())
}

/// Changes what is kept, as it is now and not as this window read it last, and gives what it is then.
pub fn change(dir: &Path, change: &mut dyn FnMut(Kept) -> Kept) -> Result<Kept, String> {
    let _held = wait(dir, KEPT_LOCK)?;
    let before = kept(dir);
    let after = change(before);
    if after != before {
        let text = serde_json::json!({ "told": after.told, "noted_ms": after.noted_ms, "looked_ms": after.looked_ms, "ahead_ms": after.ahead_ms }).to_string();
        write_atomic(&dir.join(KEPT), text.as_bytes())?;
    }
    Ok(after)
}

/// Writes down that `version` is in place.
#[cfg(target_os = "linux")]
pub fn installed(dir: &Path, version: &str) {
    // Without it the first start does not say that it is one.
    if let Err(e) = write_atomic(&dir.join(DONE), version.as_bytes()) {
        log::warn!("that the program was updated was not written down: {e}");
    }
}

/// The text of the record `name`, which is gone afterwards.
pub fn take(dir: &Path, name: &str) -> Option<String> {
    let path = dir.join(name);
    let text = std::fs::read_to_string(&path).ok();
    // Not there most of the time.
    let _ = std::fs::remove_file(&path);
    text
}

/// The version the last update put in place, once.
pub fn take_installed(dir: &Path) -> Option<String> {
    take(dir, DONE)
}
