//! Where the editor's work beside the frames runs: each piece on a thread of its own, or, in a browser, whose page has one
//! thread, on a queue the editor takes from between frames ([`take_turn`]). Whoever started it finds no difference but time: its
//! result comes through the same channel, and a wait for it ([`receive`]) does the work that stands before it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::thread::{Builder, JoinHandle};
use std::time::Duration;

use fantasymapcraft_base::Clock;
use fantasymapcraft_platform::SystemClock;

type Work = Box<dyn FnOnce()>;

thread_local! {
    static WAITING: RefCell<VecDeque<Work>> = const { RefCell::new(VecDeque::new()) };
    static QUEUED: Cell<bool> = const { Cell::new(cfg!(target_arch = "wasm32")) };
}

/// Tests: from now on this thread's editor does its work as it does in a browser.
#[doc(hidden)]
pub fn as_in_a_browser() {
    QUEUED.set(true);
}

/// Whether the editor's work takes turns with its frames, as no thread runs beside them.
pub(crate) fn none_beside() -> bool {
    QUEUED.get()
}

/// Work that was started.
pub(crate) struct Started(Option<JoinHandle<()>>);

impl Started {
    /// Waits for its end: at once on the queue, where it may not have begun.
    pub fn join(self) {
        if let Some(thread) = self.0 {
            // A panic is told by the channel it drops.
            let _ = thread.join();
        }
    }
}

/// Starts `work`, on a thread named `name` where there are threads.
pub(crate) fn start(name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<Started> {
    if QUEUED.get() {
        WAITING.with_borrow_mut(|w| w.push_back(Box::new(work)));
        return Ok(Started(None));
    }
    Builder::new().name(name.to_owned()).spawn(work).map(|t| Started(Some(t)))
}

/// Does the first work that waits: whether there was any. What it starts in its turn waits behind the rest.
fn run_next() -> bool {
    let next = WAITING.with_borrow_mut(VecDeque::pop_front);
    next.map(|work| work()).is_some()
}

/// How long the work between two frames goes on starting another piece.
const TURN: Duration = Duration::from_millis(8);

/// Does waiting work, at least one piece and then for [`TURN`]. Nothing where there are threads.
pub(crate) fn take_turn() {
    let clock = SystemClock::new();
    while run_next() && clock.now() < TURN {}
}

/// Whether work waits for a turn: there must be a next frame.
pub(crate) fn waiting() -> bool {
    WAITING.with_borrow(|w| !w.is_empty())
}

/// What `from` brings, waiting at most `within` for it, or, on the queue, for the work that waits to be done.
pub(crate) fn receive<T>(from: &Receiver<T>, within: Duration) -> Result<T, RecvTimeoutError> {
    if !QUEUED.get() {
        return from.recv_timeout(within);
    }
    loop {
        match from.try_recv() {
            Ok(got) => return Ok(got),
            Err(TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
            Err(TryRecvError::Empty) if run_next() => {}
            Err(TryRecvError::Empty) => return Err(RecvTimeoutError::Timeout),
        }
    }
}
