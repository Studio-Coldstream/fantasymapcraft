//! This computer's time zone, for times of day in what is said. Finding it reads files of the system's, which may lie on a drive
//! that does not answer, so it is found on a [`Worker`]: when the editor starts, and again when the window gets the focus back,
//! as whoever travels sets it meanwhile. Nothing waits for it: until it is known, and where it cannot be, a time is told in UTC,
//! marked so. A search that never ends keeps its one sleeping thread, and times in UTC, until the program ends, as is meant. One search is out at a time; what was found before it holds until it ends.

use std::sync::Arc;

use fantasymapcraft_base::{WallClock, Zone};

use super::Editor;
use crate::jobs::Worker;

#[derive(Default)]
pub(crate) struct FoundZone {
    zone: Option<Zone>,
    search: Option<Worker<Option<Zone>>>,
}

impl FoundZone {
    /// Starts looking for it, on no thread of the frame's; without a thread it stays as it was.
    pub(crate) fn search(&mut self, clock: &Arc<dyn WallClock>) {
        if self.search.is_none() {
            let clock = Arc::clone(clock);
            self.search = Worker::start("time zone", move |_: &_| clock.find_zone()).ok();
        }
    }

    fn poll(&mut self) {
        if let Some(found) = self.search.as_ref().and_then(Worker::poll) {
            self.search = None;
            self.zone = found.unwrap_or_default();
        }
    }
}

impl Editor {
    /// Looks for the time zone when the window gets the focus back, and takes what was found; once a frame.
    pub(crate) fn follow_zone(&mut self, ctx: &egui::Context) {
        self.zone.poll();
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
            self.zone.search(&self.host.clock);
        }
    }

    /// How many seconds the clock on the wall is ahead of UTC at `unix_ms`, where that is known by now.
    pub(crate) fn ahead_of_utc_s(&self, unix_ms: i64) -> Option<i32> {
        self.zone.zone.as_ref().and_then(|zone| zone(unix_ms))
    }

    /// Waits at most `within` for the search under way (tests): whether none is.
    #[doc(hidden)]
    pub fn wait_for_zone(&mut self, within: std::time::Duration) -> bool {
        if let Some(found) = self.zone.search.as_ref().and_then(|w| w.wait(within)) {
            (self.zone.search, self.zone.zone) = (None, found.unwrap_or_default());
        }
        self.zone.search.is_none()
    }
}
