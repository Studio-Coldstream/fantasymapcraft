//! What ends the program when no window comes back after its graphics device was lost (#323), whatever the thread of the window hangs in: a
//! driver in the middle of its reset can keep an opening for good.
//!
//! Each recovery has a deadline of its own ([`Recoveries::watch`]), from the loss until its window is open ([`Recoveries::over`]), over as many
//! tries as it takes. A deadline that is left from an earlier recovery finds that it is not the one under way, and ends nothing.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The recoveries of one run: the number of the one under way, 0 for none.
#[derive(Default)]
pub struct Recoveries {
    under_way: Arc<AtomicU64>,
    begun: Cell<u64>,
}

impl Recoveries {
    pub fn under_way(&self) -> bool {
        self.under_way.load(Ordering::Acquire) != 0
    }

    /// A recovery begins, unless one is under way: once `wait` has returned, `end` is called if it still is. Both on a thread of their own.
    pub fn watch(&self, wait: impl FnOnce() + Send + 'static, end: impl FnOnce() + Send + 'static) {
        if self.under_way() {
            return;
        }
        let this = self.begun.get() + 1;
        self.begun.set(this);
        self.under_way.store(this, Ordering::Release);
        let under_way = Arc::clone(&self.under_way);
        let watching = std::thread::Builder::new().name("a window after a loss".to_owned()).spawn(move || {
            wait();
            if under_way.compare_exchange(this, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                end();
            }
        });
        if let Err(e) = watching {
            eprintln!("Nothing watches that a window comes back: {e}");
        }
    }

    /// The recovery under way, if any, has come to its end: its window is open, or none is tried any more.
    pub fn over(&self) {
        self.under_way.store(0, Ordering::Release);
    }
}

/// Returns after `time` in which the computer was awake: a sleep in the middle counts for a second at most, however the system counts it.
pub fn awake_for(time: Duration) {
    let step = Duration::from_secs(1);
    for _ in 0..time.as_secs() {
        std::thread::sleep(step);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, Sender, channel};

    use super::*;

    /// A recovery watched by a deadline that comes when the test says so, and whether it has ended the program then.
    fn watched(all: &Recoveries) -> (Sender<()>, Receiver<bool>) {
        let (come, comes) = channel::<()>();
        let (ended, ends) = channel();
        // What was never ended is told by the sender let go with `wait`.
        all.watch(
            move || {
                let _ = comes.recv();
            },
            move || {
                let _ = ended.send(true);
            },
        );
        (come, ends)
    }

    /// The first deadline comes once its own window is long open and the next recovery is under way: it ends nothing, and the next one's does.
    #[test]
    fn a_deadline_ends_its_own_recovery_and_no_later_one() {
        let all = Recoveries::default();
        let (first, first_ends) = watched(&all);
        all.over();
        let (second, second_ends) = watched(&all);
        drop(first);
        assert!(first_ends.recv().is_err(), "the first deadline ended a later recovery");
        assert!(all.under_way());
        drop(second);
        assert_eq!(second_ends.recv(), Ok(true));
    }

    /// Asked for a window again and again, and none comes: the first deadline holds, and is not begun anew.
    #[test]
    fn a_recovery_keeps_its_deadline_over_every_try() {
        let all = Recoveries::default();
        let (first, first_ends) = watched(&all);
        let (_again, again_ends) = watched(&all);
        assert!(again_ends.recv().is_err(), "a second deadline for the same recovery");
        drop(first);
        assert_eq!(first_ends.recv(), Ok(true));
    }

    /// Its window opened in time, and nothing was lost since.
    #[test]
    fn a_window_that_came_is_left_alone() {
        let all = Recoveries::default();
        let (come, ends) = watched(&all);
        all.over();
        drop(come);
        assert!(ends.recv().is_err());
    }
}
