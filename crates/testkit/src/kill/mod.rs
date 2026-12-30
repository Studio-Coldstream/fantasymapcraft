//! The durability harness (architecture §3.5, §10.1 P0b): a toy document edited through the
//! journal, killed at random points, recovered and checked against what was acknowledged.
//!
//! - [`doc`]: the toy document, a counter map with large blobs.
//! - [`toy`]: the toy engine over the journal ([`toy::Toy`]), every procedure of §3.5, and the model
//!   of what was acknowledged that a recovered folder is checked against ([`toy::Model::check`]).
//! - [`script`]: the random actions both harnesses take, deterministic per seed.
//! - [`memory`]: the kill test on the in-memory file system: crash injection at step boundaries
//!   and inside every procedure (kills, torn writes, failed syncs, failed renames, a full disk),
//!   with either reboot model. It simulates **power loss**: whatever was not synced is lost, or
//!   kept in any part ([`crate::memfs::Outcome`]). It proves the protocol right under the
//!   durability model memfs assumes (see [`crate::memfs`]), on every operating system, and is
//!   reproducible exactly from its seed.
//! - [`process`]: the kill test with a real process on the native file system (`platform::fs`):
//!   a child process runs the same script and is killed at a random moment; the parent recovers
//!   the folder and checks it against what the child reported acknowledged. It simulates a
//!   **process crash**, not power loss: the operating system keeps everything the child wrote,
//!   synced or not. It proves that recovery, start and the native directory capability work on the
//!   real file system of the system it runs on (names, renames, removals, reads of files another
//!   process was writing, handles a dead process held) and that nothing acknowledged is lost when
//!   a process dies anywhere; it does not prove that a sync reaches the disk, which only a power
//!   cut could show. Kill moments are random in time, so a run is not exactly reproducible; its
//!   seed reproduces the child's script.
//!
//! Every check returns a [`Violation`] instead of panicking; the harnesses add the seed and the
//! step to it, so a failure reproduces.

pub mod doc;
pub mod memory;
#[cfg(any(unix, windows))]
pub mod process;
pub mod script;
pub mod toy;

use std::fmt;

use fantasymapcraft_base::io::OwnedDir;
use fantasymapcraft_journal::JournalError;

use crate::memfs::MemDir;

/// SplitMix64, for reproducible scripts, edits and fault points.
#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value below `n` (0 for `n` 0).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64().checked_rem(n).unwrap_or(0)
    }
}

/// A broken invariant, or a harness that cannot go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation(pub String);

impl Violation {
    pub fn new(what: impl Into<String>) -> Self {
        Self(what.into())
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `Ok` when `ok`, else the violation `what` describes.
pub fn ensure(ok: bool, what: impl FnOnce() -> String) -> Result<(), Violation> {
    if ok { Ok(()) } else { Err(Violation(what())) }
}

/// Why a toy step failed: the journal refused or failed (as an injected fault makes it), the model
/// found a violation, or an observer stopped the script ([`script::Observer`]).
#[derive(Debug)]
pub enum Error {
    Journal(JournalError),
    Violation(Violation),
    Stopped,
}

impl From<JournalError> for Error {
    fn from(e: JournalError) -> Self {
        Error::Journal(e)
    }
}

impl From<Violation> for Error {
    fn from(v: Violation) -> Self {
        Error::Violation(v)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Journal(e) => write!(f, "journal: {e}"),
            Error::Violation(v) => write!(f, "violation: {v}"),
            Error::Stopped => f.write_str("stopped by the observer"),
        }
    }
}

/// A map on the in-memory file system: the recovery folder is this directory, the user's file is
/// in the directory `user` beside it.
impl toy::Folders for MemDir {
    fn recovery(&self) -> OwnedDir {
        OwnedDir::new(Box::new(self.clone()))
    }

    fn user(&self) -> OwnedDir {
        OwnedDir::new(Box::new(self.fs().dir("user")))
    }
}
