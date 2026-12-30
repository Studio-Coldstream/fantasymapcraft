//! Who may use the graphics driver while other tests run, for this crate's tests and `ui-egui`'s: those on the shared device all at once, one with a device of
//! its own when nobody else does. D3D12's software adapter (WARP) reads memory that is not there when two devices are at work at the same time (#53).

use std::cell::RefCell;
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

static DRIVER: RwLock<()> = RwLock::new(());

enum Turn {
    Shared { _held: RwLockReadGuard<'static, ()> },
    Alone { _held: RwLockWriteGuard<'static, ()> },
}

thread_local! {
    /// Held until the test's thread ends, which is after all the test had.
    static TURN: RefCell<Option<Turn>> = const { RefCell::new(None) };
}

/// Before the shared device is asked for. A test that has the driver to itself keeps it so.
pub fn shared() {
    TURN.with_borrow_mut(|turn| {
        if turn.is_none() {
            *turn = Some(Turn::Shared { _held: DRIVER.read().unwrap_or_else(PoisonError::into_inner) });
        }
    });
}

/// Until the shared device has done all it was given: a test that ended may have left it at work.
pub fn at_rest(shared: &fantasymapcraft_gpu::Gpu) {
    shared.device().poll(wgpu::PollType::wait_indefinitely()).unwrap();
}

/// Before a device of a test's own is opened, and before that test uses the shared one: waits until no other test uses the driver.
pub fn alone() {
    TURN.with_borrow_mut(|turn| {
        if !matches!(turn, Some(Turn::Alone { .. })) {
            // Its own turn, or that of the test before it on this thread, would be waited for without an end.
            *turn = None;
            *turn = Some(Turn::Alone { _held: DRIVER.write().unwrap_or_else(PoisonError::into_inner) });
        }
    });
}
