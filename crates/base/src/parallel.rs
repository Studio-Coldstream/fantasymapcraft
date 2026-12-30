//! Parallel work with canonical results (architecture §1.1, §4.3).
//!
//! Hosts implement [`Parallel`] for the session's work; [`Threads`] is for one long job of its own, such as an export's
//! picture. Whatever runs jobs in whatever order, [`map`] returns the results in the
//! order of the inputs, so one thread and many give identical results.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

/// Runs independent jobs, possibly at once on several threads.
pub trait Parallel: Send + Sync {
    /// Call `job(i)` for each `i` in `0..n`, in any order and on any threads, and return when all
    /// calls have returned. Each index once.
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync));
}

/// Runs jobs on this thread and as many more, made for the call, as make up the number; on this one alone where no
/// thread can be made.
#[derive(Clone, Copy, Debug)]
pub struct Threads(pub usize);

impl Threads {
    /// As many as the computer runs at once, at most `most`.
    pub fn up_to(most: usize) -> Threads {
        Threads(std::thread::available_parallelism().map_or(1, usize::from).min(most))
    }
}

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        let run = || {
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                job(i);
            }
        };
        std::thread::scope(|s| {
            for _ in 1..self.0.min(n) {
                // One that cannot be made is done without: the others take its jobs.
                if std::thread::Builder::new().spawn_scoped(s, run).is_err() {
                    break;
                }
            }
            run();
        });
    }
}

/// A [`Parallel`] with at most `workers` jobs running at once: that many slots, each
/// taking the next index until none is left. Results are merged by index as before, so the bound
/// changes no result.
pub struct Bounded<'a> {
    pub inner: &'a dyn Parallel,
    pub workers: usize,
}

impl Parallel for Bounded<'_> {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        self.inner.for_each_index(self.workers.min(n), &|_| {
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                job(i);
            }
        });
    }
}

/// `f` applied to every item, with the results in the order of `items`, however `parallel`
/// schedules the calls. Results are merged by index, so a caller that folds them in order gets the
/// same answer with one thread or many.
///
/// **Precondition for deterministic results:** `f`'s result depends only on its item, not on the
/// order or thread of the calls (no shared counters, no shared random state, no interior
/// mutability that one call leaves for another), and `items` is already in canonical order.
/// Scheduling cannot change the result then; `map` cannot make a callback that depends on it
/// deterministic. An index the implementation skipped is computed on this
/// thread, and a second result for an index is ignored, so the result is complete either way.
pub fn map<T, R, F>(parallel: &(impl Parallel + ?Sized), items: &[T], f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    let (tx, rx) = mpsc::channel();
    parallel.for_each_index(items.len(), &|i| {
        if let Some(item) = items.get(i) {
            // The receiver outlives every job, so the send cannot fail.
            let _ = tx.send((i, f(item)));
        }
    });
    drop(tx);
    let mut slots: Vec<Option<R>> = std::iter::repeat_with(|| None).take(items.len()).collect();
    for (i, r) in rx {
        if let Some(slot @ None) = slots.get_mut(i) {
            *slot = Some(r);
        }
    }
    slots.into_iter().zip(items).map(|(slot, item)| slot.unwrap_or_else(|| f(item))).collect()
}
