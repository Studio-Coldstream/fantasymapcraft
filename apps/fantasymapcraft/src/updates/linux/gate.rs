//! The one place where the end of the program and the replacing of its files meet: whichever comes first shuts the other out. One number says all of it, so
//! there is no moment between asking and taking.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use craft_update::Stop;

/// No map is being written.
const MAY: u64 = 1;
/// The program is about to end.
const CLOSING: u64 = 2;
/// Files are being replaced.
const INSTALLING: u64 = 4;
/// Above these: since when, in milliseconds after the first of all, that the program may end all the same. 0: it waits for the end.
const GOES_ON: u32 = 3;

fn now() -> u64 {
    static FIRST: OnceLock<Instant> = OnceLock::new();
    u64::try_from(FIRST.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX >> GOES_ON)
}

#[derive(Default)]
pub struct Gate(AtomicU64);

impl Gate {
    /// Changes the state to what `to` makes of it, unless that is nothing.
    fn change(&self, to: impl Fn(u64) -> Option<u64>) -> bool {
        self.0.try_update(Ordering::SeqCst, Ordering::SeqCst, to).is_ok()
    }

    /// Whether the files may be replaced as far as the maps are concerned.
    pub fn may(&self, may: bool) {
        self.change(|state| Some(if may { state | MAY } else { state & !MAY }));
    }

    /// The program is about to end, and nothing is replaced from now on: `false`, and nothing changed, while files are being replaced by what would end with
    /// it, or have been for less than was agreed by what would not. Or (`closing` false) it goes on after all.
    pub fn close(&self, closing: bool) -> bool {
        self.change(|state| {
            let from = state >> GOES_ON;
            let busy = state & INSTALLING != 0 && (from == 0 || now() < from);
            if closing { (!busy).then_some(state | CLOSING) } else { Some(state & !CLOSING) }
        })
    }

    /// Waits until the files may be replaced, and keeps the program from ending until what this gives is dropped; what goes on by itself keeps it no longer
    /// than `patience`.
    pub fn enter(&self, stop: &Stop, patience: Option<Duration>) -> Result<Installing<'_>, String> {
        loop {
            stop.check()?;
            let from = patience.map_or(0, |patience| now().saturating_add(u64::try_from(patience.as_millis()).unwrap_or(u64::MAX >> 4)).max(1));
            if self.change(|state| (state == MAY).then_some(MAY | INSTALLING | from << GOES_ON)) {
                return Ok(Installing(self));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub struct Installing<'a>(&'a Gate);

impl Drop for Installing<'_> {
    fn drop(&mut self) {
        self.0.change(|state| Some(state & (MAY | CLOSING)));
    }
}
