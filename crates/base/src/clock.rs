//! Time, injected (architecture §1.1, §7.3): crates below `platform` never read a clock themselves.
//! `platform` implements [`Clock`] with `std::time::Instant` on native targets and `web-time` on
//! wasm; tests use a clock they move by hand.

use std::sync::Arc;
use std::time::Duration;

/// A monotonic clock, for stamping input samples and timing latency. Never wall-clock time, and
/// never an input to document content.
pub trait Clock: Send + Sync {
    /// Time since this clock's origin (an arbitrary instant, such as the session start). Never
    /// decreases between calls.
    fn now(&self) -> Duration;
}

/// Wall-clock time as Unix milliseconds, for the few things that must outlive a process: when a
/// closed map's invocation ledger expires (§3.2), and when a map was last edited or saved. Never an input to document content.
pub trait WallClock: Send + Sync {
    /// Milliseconds since 1970-01-01T00:00:00Z. May go back when the system's clock is set back.
    fn unix_ms(&self) -> i64;

    /// This computer's time zone as it is set now; `None` where that is not known. It may read files and wait for them, so it is
    /// asked for on no frame.
    fn find_zone(&self) -> Option<Zone> {
        None
    }
}

/// A time zone: how many seconds the clock on the wall is ahead of UTC at a time in Unix milliseconds, `None` for one it has no
/// answer for. It reads nothing.
pub type Zone = Arc<dyn Fn(i64) -> Option<i32> + Send + Sync>;
