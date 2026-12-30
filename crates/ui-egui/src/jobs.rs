//! Jobs off the frame: an export runs on a thread of its own, through the same registered job
//! the CLI and MCP run (`export.png`, `export.svg`), with progress and cancellation (§5.7).
//!
//! The job is admitted against the editor's session (`Registry::prepare_job`): the committed map
//! is pinned there and the job's working memory reserved there until the job is dropped, so edits
//! made while it runs are measured against the same budget. The thread gets only the prepared job
//! (the pinned map, the look, the packs), never the session. A job that needs more memory than it
//! was given comes back ([`Done::NeedsRoom`]), and runs again once the session gave it more
//! ([`Job::resume`]).
//!
//! A [`Worker`] runs the editor's own work off the frame, which is no registered command: the
//! canvas's hit index and what a selection box holds (R5 V2c). It gets an owned snapshot (a map
//! shares its parts, so a clone is cheap), is cancelled when it is dropped, so work superseded by a
//! newer view stops at its next check, and what it holds is counted by its owner once it is done.
//! The map's file is written on one too (R5 V3c2: `app/files.rs`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

use egui::Context;
use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_derive::{CancelToken, Progress};
use fantasymapcraft_engine::{Authority, Outcome, PreparedJob, Refusal, ToolError};

use crate::i18n::tr;
use crate::threads;

/// A job's progress, written by its thread and read by the frame.
#[derive(Default)]
struct Meter {
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress for Meter {
    fn report(&self, done: u64, total: u64) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(done.min(total), Ordering::Relaxed);
    }
}

/// How a job's run ended.
pub enum Done {
    Finished(Box<Outcome>),
    /// It wrote nothing: it needs this many bytes to draw with, more than it was given.
    NeedsRoom(Box<PreparedJob>, u64),
    Refused(ToolError),
}

/// A running job.
pub struct Job {
    /// The command's title (a translation key).
    pub title: &'static str,
    authority: Authority,
    meter: Arc<Meter>,
    cancel: CancelToken,
    result: Receiver<Done>,
    /// How its run ended, when [`Job::wait`] heard it first.
    ended: Option<Done>,
    /// Whether it runs a second time, in the room it asked for.
    resumed: bool,
}

impl Job {
    /// Runs `prepared` on a thread of its own; its pin and reservation go when it finishes.
    pub fn start(prepared: PreparedJob, title: &'static str, authority: Authority) -> Job {
        let (meter, cancel) = (Arc::new(Meter::default()), CancelToken::new());
        let result = spawn(prepared, &authority, &meter, &cancel);
        Job { title, authority, meter, cancel, result, ended: None, resumed: false }
    }

    /// Runs `prepared`, which this job handed back ([`Done::NeedsRoom`]), again.
    pub fn resume(&mut self, prepared: PreparedJob) {
        self.result = spawn(prepared, &self.authority, &self.meter, &self.cancel);
        self.resumed = true;
    }

    pub fn resumed(&self) -> bool {
        self.resumed
    }

    /// How far it is, 0 to 1, when it has said.
    pub fn fraction(&self) -> Option<f32> {
        let total = self.meter.total.load(Ordering::Relaxed);
        (total > 0).then(|| (self.meter.done.load(Ordering::Relaxed) as f64 / total as f64) as f32)
    }

    /// Asks it to stop at its next check.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Its result, once it has finished.
    pub fn poll(&mut self) -> Option<Done> {
        if let Some(done) = self.ended.take() {
            return Some(done);
        }
        match self.result.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Done::Refused(ToolError::Failed(Message::new("The job stopped without a result.")))),
        }
    }

    /// Waits at most `within` for its run to end (tests): whether it has. [`Job::poll`] then
    /// gives how.
    pub fn wait(&mut self, within: Duration) -> bool {
        if self.ended.is_none() {
            self.ended = threads::receive(&self.result, within).ok();
        }
        self.ended.is_some()
    }
}

/// Runs `prepared` on a thread of its own, which hands back how it ended.
fn spawn(mut prepared: PreparedJob, authority: &Authority, meter: &Arc<Meter>, cancel: &CancelToken) -> Receiver<Done> {
    let (send, result) = channel();
    let (authority, meter, cancel) = (authority.clone(), Arc::clone(meter), cancel.clone());
    let spawned = threads::start(&format!("job {}", prepared.tool()), move || {
        let ran = prepared.run(&authority, &cancel, meter.as_ref());
        // The pin and the reservation are let go before the frame hears of the end.
        let done = match ran {
            Err(Refusal { error: ToolError::OverBudget { needed, .. }, .. }) => Done::NeedsRoom(Box::new(prepared), needed),
            ended => {
                drop(prepared);
                ended.map_or_else(|r| Done::Refused(r.error), |o| Done::Finished(Box::new(o)))
            }
        };
        // The frame may have gone (the editor closed): nobody to tell.
        let _ = send.send(done);
    });
    if let Err(e) = spawned {
        // The receiver reports it as a failed job.
        let (send, result) = channel();
        let _ = send.send(Done::Refused(ToolError::Failed(Message::new("The job could not start: {error}").with("error", Arg::Literal(e.to_string())))));
        return result;
    }
    result
}

/// Work on a thread of its own, cancelled when dropped (see the [module](self) docs).
pub struct Worker<T> {
    cancel: CancelToken,
    result: Receiver<T>,
}

impl<T: Send + 'static> Worker<T> {
    /// Runs `work` on a thread named `name`; it reads the token at its checks.
    pub fn start(name: &str, work: impl FnOnce(&CancelToken) -> T + Send + 'static) -> Result<Worker<T>, String> {
        Self::start_inner(name, None, work)
    }

    /// Runs `work` on a thread named `name` and asks `repaint` for a frame once its result is
    /// handed back (and when the thread ends without one), so the owner takes it on that frame
    /// with no polling in between: what nothing else asks a frame for (a probe of the recent
    /// maps on a disk that does not answer) rests until the worker wakes it.
    pub fn start_waking(name: &str, repaint: Context, work: impl FnOnce(&CancelToken) -> T + Send + 'static) -> Result<Worker<T>, String> {
        Self::start_inner(name, Some(repaint), work)
    }

    fn start_inner(name: &str, repaint: Option<Context>, work: impl FnOnce(&CancelToken) -> T + Send + 'static) -> Result<Worker<T>, String> {
        let cancel = CancelToken::new();
        let (send, result) = channel();
        let c = cancel.clone();
        let lang = crate::i18n::lang();
        threads::start(name, move || {
            // Dropped after the send below (and while unwinding a panic in `work`):
            // the wake never precedes the result it announces.
            struct Wake(Option<Context>);
            impl Drop for Wake {
                fn drop(&mut self) {
                    if let Some(ctx) = &self.0 {
                        ctx.request_repaint();
                    }
                }
            }
            let _wake = Wake(repaint);
            crate::i18n::speak(lang);
            // The owner may have dropped it: nobody to tell.
            let _ = send.send(work(&c));
        })
        .map_err(|e| format!("{} {e}", tr("The job could not start:")))?;
        Ok(Worker { cancel, result })
    }

    /// Asks it to stop at its next check.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Whether it was asked to stop, though it may have ended before it heard.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Its result once it has finished; `Some(Err)` when its thread ended without one (a panic).
    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.result.try_recv() {
            Ok(r) => Some(Ok(r)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(tr("The job stopped without a result.").to_owned())),
        }
    }

    /// Its result, waiting at most `within` for it: `None` when it has not finished by then (a
    /// quit waiting for the map's file, bounded; tests).
    pub fn wait(&self, within: Duration) -> Option<Result<T, String>> {
        match threads::receive(&self.result, within) {
            Ok(r) => Some(Ok(r)),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Err(tr("The job stopped without a result.").to_owned())),
        }
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
