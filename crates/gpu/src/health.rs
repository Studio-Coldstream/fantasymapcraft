//! What became of the device: lost, or an error nobody asked for, recorded instead of panicked on.
//!
//! wgpu's own handler of an error nobody captured panics, and `Device::poll` panics on a device its driver
//! took away, whatever the handler. [`DeviceHealth::watch`] records both, so that this crate refuses
//! ([`crate::GpuError::DeviceLost`], [`crate::GpuError::DeviceError`]) and the host opens a device again:
//! [`Recovery`] says when to stop trying the graphics card.
//!
//! The names and what they do are those of craft-libs' `craft-gpu-device`, of which this is the part needed until
//! our pin has that crate; it goes then.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Why the device cannot be used any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// It was lost: the driver was reset or updated, the computer slept, the card was taken out, or it was destroyed.
    Lost(String),
    /// wgpu reported an error nobody captured (out of memory, invalid use): what it draws cannot be trusted.
    Error(String),
}

impl Fault {
    pub fn is_lost(&self) -> bool {
        matches!(self, Fault::Lost(_))
    }

    /// The driver's or wgpu's words.
    pub fn detail(&self) -> &str {
        match self {
            Fault::Lost(s) | Fault::Error(s) => s,
        }
    }
}

#[derive(Default)]
struct Inner {
    /// The first loss, and the first error, as told.
    lost: OnceLock<String>,
    error: OnceLock<String>,
    /// wgpu told of the loss itself, or a poll panicked: nothing more comes of polling.
    polled_out: AtomicBool,
}

/// The health of one device; every clone tells the same.
#[derive(Clone, Default)]
pub struct DeviceHealth(Arc<Inner>);

impl std::fmt::Debug for DeviceHealth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceHealth").field("fault", &self.fault()).finish()
    }
}

impl DeviceHealth {
    /// Records `device`'s loss and its uncaptured errors from now on, in place of any handler set before. `wake` is
    /// called after each: from whatever thread wgpu was called on, with its locks held, so it must not call wgpu.
    pub fn watch(device: &wgpu::Device, wake: impl Fn() + Send + Sync + 'static) -> DeviceHealth {
        let health = DeviceHealth::default();
        let wake = Arc::new(wake);
        let (told, called) = (health.clone(), Arc::clone(&wake));
        device.set_device_lost_callback(move |reason, text| {
            told.0.polled_out.store(true, Ordering::Release);
            told.mark(Fault::Lost(if text.is_empty() { format!("{reason:?}") } else { text }));
            called();
        });
        let told = health.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            told.mark(Fault::Error(e.to_string()));
            wake();
        }));
        health
    }

    /// Records `fault`: the first loss, and the first error.
    pub fn mark(&self, fault: Fault) {
        let _ = match fault {
            Fault::Lost(text) => self.0.lost.set(text),
            Fault::Error(text) => self.0.error.set(text),
        };
    }

    /// Why the device cannot be used, if it cannot; a loss before an error, which often comes of one.
    pub fn fault(&self) -> Option<Fault> {
        let lost = self.0.lost.get().map(|t| Fault::Lost(t.clone()));
        lost.or_else(|| self.0.error.get().map(|t| Fault::Error(t.clone())))
    }

    pub fn device_lost(&self) -> bool {
        self.0.lost.get().is_some()
    }

    /// Asks the device, without waiting, whether it is still there: a loss while nothing was drawn is found so.
    pub fn probe(&self, device: &wgpu::Device) {
        let _ = self.poll_by(|| device.poll(wgpu::PollType::Poll));
    }

    /// What `poll` gives, or `None` where the device is gone, before it or found so by its panic.
    pub(crate) fn poll_by<T>(&self, poll: impl FnOnce() -> T) -> Option<T> {
        if self.0.polled_out.load(Ordering::Acquire) {
            return None;
        }
        // wgpu panics here when the driver says the device is gone, and offers nothing that does not.
        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(poll));
        if polled.is_err() {
            self.0.polled_out.store(true, Ordering::Release);
            self.mark(Fault::Lost("the device no longer answers".into()));
        }
        polled.ok()
    }
}

/// When losses again and again move drawing off the graphics card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveryPolicy {
    /// The losses within [`RecoveryPolicy::window`] after which it is not tried again.
    pub max_losses: usize,
    pub window: Duration,
}

impl Default for RecoveryPolicy {
    fn default() -> Self {
        RecoveryPolicy { max_losses: 3, window: Duration::from_secs(600) }
    }
}

/// The losses seen, and whether to draw in software from now on.
#[derive(Clone, Debug, Default)]
pub struct Recovery {
    policy: RecoveryPolicy,
    losses: VecDeque<Duration>,
    software: bool,
}

impl Recovery {
    pub fn new(policy: RecoveryPolicy) -> Recovery {
        Recovery { policy, ..Default::default() }
    }

    /// Records a loss at `at` (a clock that never goes back, the host's); whether the next device is to be a software one.
    pub fn lost(&mut self, at: Duration) -> bool {
        self.losses.push_back(at);
        while self.losses.front().is_some_and(|first| at.saturating_sub(*first) > self.policy.window) {
            self.losses.pop_front();
        }
        self.software |= self.losses.len() >= self.policy.max_losses;
        self.software
    }

    pub fn software(&self) -> bool {
        self.software
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losses_close_together_move_to_software_for_good_and_losses_far_apart_do_not() {
        let policy = RecoveryPolicy::default();
        let mut close = Recovery::new(policy);
        let last = (0..policy.max_losses).map(|n| close.lost(Duration::from_secs(n as u64))).collect::<Vec<_>>();
        assert_eq!(last.iter().position(|s| *s), Some(policy.max_losses - 1), "only the last of them");
        assert!(close.lost(policy.window * 9), "and it stays so");

        let mut apart = Recovery::new(policy);
        assert!((1..20).all(|n| !apart.lost((policy.window + Duration::from_secs(1)) * n)));
    }

    #[test]
    fn a_poll_that_panics_is_a_loss_and_the_device_is_not_polled_again() {
        let health = DeviceHealth::default();
        assert_eq!(health.poll_by(|| 7), Some(7));
        assert_eq!(health.poll_by(|| -> u8 { panic!("Error in Device::poll: Parent device is lost") }), None);
        assert!(health.device_lost());
        assert_eq!(health.poll_by(|| 7), None);
    }

    #[test]
    fn a_loss_is_told_before_the_errors_that_came_of_it() {
        let health = DeviceHealth::default();
        health.mark(Fault::Error("a buffer is invalid".into()));
        assert!(!health.device_lost());
        health.mark(Fault::Lost("reset".into()));
        assert_eq!(health.fault(), Some(Fault::Lost("reset".into())));
    }
}
