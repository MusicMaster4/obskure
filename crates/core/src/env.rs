use crate::clock::Clock;
use crate::device::{DeviceKey, Provider};
use crate::error::{Error, Result};
use crate::throttle::Throttle;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// What the vault needs from the outside world: this computer's sealing key,
/// a clock, and what must outlive a lock: the wrong-answer counter and the
/// newest authenticator step spent.
///
/// Create one at startup and keep it for the life of the process. Every vault
/// state holds a clone, so both survive locking and unlocking.
#[derive(Clone)]
pub struct Env {
    device: Arc<dyn DeviceKey>,
    clock: Arc<dyn Clock>,
    throttle: Arc<Mutex<Throttle>>,
    spent_step: Arc<AtomicU64>,
}

impl Env {
    pub fn new(device: Arc<dyn DeviceKey>, clock: Arc<dyn Clock>) -> Self {
        Env {
            device,
            clock,
            throttle: Arc::default(),
            spent_step: Arc::default(),
        }
    }

    pub fn now(&self) -> u64 {
        self.clock.now_ms()
    }

    pub fn sealed_by(&self) -> Provider {
        self.device.provider()
    }

    /// Epoch ms before which passwords and codes are refused, if a wait is running.
    pub fn retry_at(&self) -> Option<u64> {
        self.throttle().retry_at(self.now())
    }

    pub(crate) fn device(&self) -> &dyn DeviceKey {
        &*self.device
    }

    /// Runs a password or recovery key check under the throttle. Wrong ones count.
    pub(crate) fn attempt<T>(&self, check: impl FnOnce() -> Result<T>) -> Result<T> {
        self.counted(check, |e| {
            matches!(e, Error::WrongPassword | Error::WrongRecoveryKey)
        })
    }

    /// Runs an authenticator code check under the same throttle. Wrong codes count.
    pub(crate) fn attempt_code<T>(&self, check: impl FnOnce() -> Result<T>) -> Result<T> {
        self.counted(check, |e| matches!(e, Error::WrongCode { .. }))
    }

    /// A right answer gives its attempt back but clears nothing: only `unlocked` does,
    /// so a known password cannot buy endless code guesses.
    fn counted<T>(
        &self,
        check: impl FnOnce() -> Result<T>,
        counts: impl Fn(&Error) -> bool,
    ) -> Result<T> {
        let ticket = self.throttle().begin(self.now())?;
        let result = check();
        if !result.as_ref().is_err_and(&counts) {
            self.throttle().void(ticket);
        }
        result
    }

    /// The vault opened: the count starts again.
    pub(crate) fn unlocked(&self) {
        self.throttle().succeed();
    }

    /// The newest authenticator step used in this process. A step kept only in memory,
    /// because the disk refused it, still works once.
    pub(crate) fn spent_step(&self) -> u64 {
        self.spent_step.load(Ordering::SeqCst)
    }

    pub(crate) fn spend_step(&self, step: u64) {
        self.spent_step.fetch_max(step, Ordering::SeqCst);
    }

    /// A new authenticator took over at `step`: what the old one spent says nothing about it.
    pub(crate) fn new_authenticator(&self, step: u64) {
        self.spent_step.store(step, Ordering::SeqCst);
    }

    fn throttle(&self) -> MutexGuard<'_, Throttle> {
        // A panic elsewhere cannot leave the counter half-written: keep using it.
        self.throttle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
