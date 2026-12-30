//! What each part of a frame took (#328 3c-1), for the canvas budgets program: the engine's phases
//! (`fantasymapcraft_engine::Phase`), the strokes fed, the canvas and its uploads, timed on the
//! host's monotonic clock. Off in the app: with no [`FrameParts`] the editor reads no clock for it
//! and keeps nothing.
//!
//! Each part is given its own time: while an inner part runs, the outer one's stands still. So the
//! parts of a frame add up to no more than the frame, and what is left is everything
//! without a part of its own (the panels, the keys and egui, and the editor's own work beside the
//! engine: its workers polled and started, lost batches recovered, the canvas prepared).

use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};
use std::time::Duration;

use fantasymapcraft_base::Clock;
use fantasymapcraft_engine::{Phase, PhaseWatch};

/// A part of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramePart {
    /// The session's work on the frame.
    Engine(Phase),
    /// The pen's samples fed to the session and a stroke begun or sealed, beside the engine's own
    /// phases (its envelope journalled, what it stages).
    Strokes,
    /// The canvas shown and composited, beside the parts below.
    Canvas,
    /// The coast treatments the view needs: what their worker finished taken, the next started, what
    /// is kept, and whether the tiles wait for one.
    Coasts,
    /// The selection's frame: pruned after an edit, the index the view needs started or taken.
    Selection,
    /// Which tiles are on screen, what the lane handed back, what is still wanted asked of it.
    Tiles,
    /// The picture: the frame composited on the GPU (the live coast under a wet land stroke with
    /// it), and the navigator's taken or asked for and drawn.
    Picture,
    /// Tiles drawn off the frame, and a live coast's cells, put in the atlas (or egui's textures).
    Uploads,
}

impl FramePart {
    /// How many parts there are.
    pub const COUNT: usize = Phase::ALL.len() + 7;

    /// Its place in [`FrameTimes::parts`].
    pub fn index(self) -> usize {
        match self {
            FramePart::Engine(p) => p.index(),
            FramePart::Strokes => Phase::ALL.len(),
            FramePart::Canvas => Phase::ALL.len() + 1,
            FramePart::Uploads => Phase::ALL.len() + 2,
            FramePart::Coasts => Phase::ALL.len() + 3,
            FramePart::Selection => Phase::ALL.len() + 4,
            FramePart::Tiles => Phase::ALL.len() + 5,
            FramePart::Picture => Phase::ALL.len() + 6,
        }
    }
}

/// One frame's record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTimes {
    /// `Editor::ui`'s whole time.
    pub total: Duration,
    /// Each part's own time, and how many times it was entered, by [`FramePart::index`].
    pub parts: [(Duration, u32); FramePart::COUNT],
    /// How many of the rotations that fell in it were refused: the journal was not compacted, and
    /// the next commit tries again.
    pub rotations_refused: u32,
}

impl FrameTimes {
    /// `part`'s own time.
    pub fn time(&self, part: FramePart) -> Duration {
        self.parts.get(part.index()).map_or(Duration::ZERO, |p| p.0)
    }

    /// How many times `part` was entered.
    pub fn entered(&self, part: FramePart) -> u32 {
        self.parts.get(part.index()).map_or(0, |p| p.1)
    }

    /// Whether a rotation of the journal that was due fell in it.
    pub fn rotated(&self) -> bool {
        self.entered(FramePart::Engine(Phase::Rotate)) > 0
    }
}

/// The most frames kept before they are taken.
const MAX_FRAMES: usize = 65_536;

/// The record being made: the frame under way, the parts it is in (innermost last), and the last
/// reading of the clock.
#[derive(Debug, Default)]
struct Under {
    began: Duration,
    last: Duration,
    within: Vec<FramePart>,
    frame: FrameTimes,
    done: Vec<FrameTimes>,
}

impl Under {
    /// Gives the time since the last reading to the part the frame is in.
    fn tick(&mut self, now: Duration) {
        let since = now.saturating_sub(self.last);
        self.last = now;
        if let Some(p) = self.within.last().and_then(|p| self.frame.parts.get_mut(p.index())) {
            p.0 = p.0.saturating_add(since);
        }
    }
}

/// The frames' clock and record, shared by the editor, its session and its canvas, all on the
/// frame's thread.
pub(crate) struct FrameParts {
    clock: Arc<dyn Clock>,
    under: RwLock<Under>,
}

impl std::fmt::Debug for FrameParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameParts").finish_non_exhaustive()
    }
}

impl FrameParts {
    pub fn new(clock: Arc<dyn Clock>) -> FrameParts {
        FrameParts { clock, under: RwLock::default() }
    }

    fn under(&self) -> RwLockWriteGuard<'_, Under> {
        self.under.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// A frame begins.
    pub fn begin(&self) {
        let now = self.clock.now();
        let mut u = self.under();
        (u.began, u.last) = (now, now);
        u.within.clear();
        u.frame = FrameTimes::default();
    }

    /// The frame ends: its record is kept.
    pub fn end(&self) {
        let now = self.clock.now();
        let mut u = self.under();
        u.tick(now);
        u.frame.total = now.saturating_sub(u.began);
        if u.done.len() < MAX_FRAMES {
            let frame = u.frame;
            u.done.push(frame);
        }
    }

    /// The frames recorded since the last call.
    pub fn take(&self) -> Vec<FrameTimes> {
        std::mem::take(&mut self.under().done)
    }

    fn enter_part(&self, part: FramePart) {
        let now = self.clock.now();
        let mut u = self.under();
        u.tick(now);
        u.within.push(part);
        if let Some(p) = u.frame.parts.get_mut(part.index()) {
            p.1 = p.1.saturating_add(1);
        }
    }

    fn leave_part(&self) {
        let now = self.clock.now();
        let mut u = self.under();
        u.tick(now);
        u.within.pop();
    }
}

impl PhaseWatch for FrameParts {
    fn enter(&self, phase: Phase) {
        self.enter_part(FramePart::Engine(phase));
    }

    fn leave(&self, _: Phase) {
        self.leave_part();
    }

    fn rotated(&self, compacted: bool) {
        if !compacted {
            let mut u = self.under();
            u.frame.rotations_refused = u.frame.rotations_refused.saturating_add(1);
        }
    }
}

/// The frame is in a part until this is dropped.
pub(crate) struct Within(Arc<FrameParts>);

impl Drop for Within {
    fn drop(&mut self) {
        self.0.leave_part();
    }
}

/// Enters `part` until what it gives is dropped; nothing when no frame is recorded.
pub(crate) fn within(parts: Option<&Arc<FrameParts>>, part: FramePart) -> Option<Within> {
    let parts = parts?;
    parts.enter_part(part);
    Some(Within(Arc::clone(parts)))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    /// A clock that moves only when it is told to.
    #[derive(Default)]
    struct Told(AtomicU64);

    impl Clock for Told {
        fn now(&self) -> Duration {
            Duration::from_millis(self.0.load(Ordering::Relaxed))
        }
    }

    /// Time in a part inside others is that part's alone, so a frame's parts add up to no more than
    /// the frame, even one spent wholly inside them.
    #[test]
    fn a_frames_parts_add_up_to_no_more_than_the_frame() {
        let clock = Arc::new(Told::default());
        let parts = Arc::new(FrameParts::new(Arc::<Told>::clone(&clock)));
        parts.begin();
        {
            let _commit = within(Some(&parts), FramePart::Engine(Phase::Commit));
            let _append = within(Some(&parts), FramePart::Engine(Phase::Append));
            clock.0.store(5, Ordering::Relaxed);
        }
        parts.end();
        let [frame] = parts.take()[..] else { panic!("one frame was recorded") };
        assert!(!frame.time(FramePart::Engine(Phase::Append)).is_zero());
        assert!(frame.parts.iter().map(|p| p.0).sum::<Duration>() <= frame.total, "{frame:?}");
    }
}
