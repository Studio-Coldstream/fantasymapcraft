//! A group commit's write, apart from its writer: the bytes of the groups [`Writer::begin`] took, the
//! open segment file they go to, and what the disk said. [`JournalWrite::run`] may run on another
//! thread; it touches that one file and nothing else.
//!
//! **One write at a time, by ownership.** The file goes out with the write and comes back with
//! [`WriteDone`], so until [`Writer::finish`] has it again there is nothing to write to.
//!
//! **The marker** says whose write it is and whether anybody still has it: one value, moved from the
//! write into its result, that the writer only looks at ([`Weak`](std::sync::Weak)). [`Writer::finish`]
//! takes the result that carries the marker of the write it waits for and no other, and
//! [`Writer::lost`] believes a write lost only once its marker is gone. Both types drop the file
//! before the marker, also when the thread panics, so when the marker is gone nothing can write to
//! the file any more. [`Writer::lost`] says why that order also holds for the thread that looks.
//!
//! [`Writer::begin`]: crate::Writer::begin
//! [`Writer::finish`]: crate::Writer::finish
//! [`Writer::lost`]: crate::Writer::lost

use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};

/// A group commit to write and sync ([`crate::Writer::begin`]). Dropped without being run, it is
/// lost ([`crate::Writer::lost`]).
#[must_use = "its groups are acknowledged only by Writer::finish, with what `run` returns"]
pub struct JournalWrite {
    // Before the marker: fields drop in this order (see the module's docs).
    sink: Box<dyn Sink>,
    /// Each group's encoded frames, in submission order, the commit's mark before the first.
    groups: Vec<Vec<u8>>,
    marker: Arc<()>,
}

impl JournalWrite {
    pub(crate) fn new(sink: Box<dyn Sink>, groups: Vec<Vec<u8>>, marker: Arc<()>) -> Self {
        Self { sink, groups, marker }
    }

    /// Writes every group, then syncs the file **once**; stops at the first failure. It
    /// acknowledges nothing: give what it returns to the writer ([`crate::Writer::finish`]).
    pub fn run(mut self) -> WriteDone {
        let written = self.groups.iter().try_for_each(|bytes| self.sink.write_all(bytes));
        let result = written.and_then(|()| self.sink.sync_data());
        WriteDone { sink: self.sink, result, marker: self.marker }
    }
}

/// A write that has ended, with what the disk said. Nothing of it counts until
/// [`crate::Writer::finish`] has it; dropped instead, the write is lost ([`crate::Writer::lost`]).
#[must_use = "its groups are acknowledged only by Writer::finish"]
pub struct WriteDone {
    // Before the marker: fields drop in this order (see the module's docs).
    pub(crate) sink: Box<dyn Sink>,
    pub(crate) result: Result<(), IoRefusal>,
    pub(crate) marker: Arc<()>,
}

#[cfg(test)]
mod tests {
    use std::sync::Weak;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A file that panics when written to, if asked, and counts itself in `closed` when it goes
    /// while `marker` is still there.
    struct Watched {
        panics: bool,
        marker: Weak<()>,
        closed: Arc<AtomicUsize>,
    }

    impl Drop for Watched {
        fn drop(&mut self) {
            self.closed.fetch_add(self.marker.strong_count(), Ordering::SeqCst);
        }
    }

    impl Sink for Watched {
        fn write_all(&mut self, _: &[u8]) -> Result<(), IoRefusal> {
            if self.panics {
                std::panic::resume_unwind(Box::new("a test's write panicked"));
            }
            Ok(())
        }

        fn sync_data(&mut self) -> Result<(), IoRefusal> {
            Ok(())
        }

        fn sync_all(&mut self) -> Result<(), IoRefusal> {
            Ok(())
        }
    }

    /// What becomes of a write.
    type End = fn(JournalWrite);

    /// However a write ends, its file is closed while the marker still says somebody has it: once
    /// the marker is gone, nothing can write to the file any more.
    #[test]
    fn the_file_goes_before_the_marker() {
        let end: [(&str, bool, End); 3] =
            [("not run", false, drop), ("its result dropped", false, |w| drop(w.run())), ("a panic while writing", true, |w| drop(w.run()))];
        for (how, panics, end) in end {
            let (marker, closed) = (Arc::new(()), Arc::<AtomicUsize>::default());
            let weak = Arc::downgrade(&marker);
            let sink = Watched { panics, marker: weak.clone(), closed: Arc::clone(&closed) };
            let write = JournalWrite::new(Box::new(sink), vec![vec![1]], marker);
            assert_eq!(std::thread::spawn(move || end(write)).join().is_err(), panics, "{how}");
            assert_eq!(closed.load(Ordering::SeqCst), 1, "{how}: the marker was there when the file was closed");
            assert_eq!(weak.strong_count(), 0, "{how}: and is gone now");
        }
    }
}
