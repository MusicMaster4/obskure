use crate::clock::Clock;
use crate::device::{DeviceKey, Provider};
use crate::error::{Error, Result};
use crate::throttle::Throttle;
use std::sync::{Arc, Mutex, MutexGuard};

/// What the vault needs from the outside world: this computer's sealing key,
/// a clock, and the wrong-password counter.
///
/// Create one at startup and keep it for the life of the process. Every vault
/// state holds a clone, so the throttle survives locking and unlocking.
#[derive(Clone)]
pub struct Env {
    device: Arc<dyn DeviceKey>,
    clock: Arc<dyn Clock>,
    throttle: Arc<Mutex<Throttle>>,
}

impl Env {
    pub fn new(device: Arc<dyn DeviceKey>, clock: Arc<dyn Clock>) -> Self {
        Env {
            device,
            clock,
            throttle: Arc::default(),
        }
    }

    pub fn now(&self) -> u64 {
        self.clock.now_ms()
    }

    pub fn sealed_by(&self) -> Provider {
        self.device.provider()
    }

    /// Epoch ms before which passwords are refused, if a wait is running.
    pub fn retry_at(&self) -> Option<u64> {
        self.throttle().retry_at(self.now())
    }

    pub(crate) fn device(&self) -> &dyn DeviceKey {
        &*self.device
    }

    /// Runs a password check under the throttle. Wrong passwords and recovery
    /// keys count; errors that say nothing about the password do not.
    pub(crate) fn attempt<T>(&self, check: impl FnOnce() -> Result<T>) -> Result<T> {
        self.throttle().begin(self.now())?;
        let result = check();
        let mut throttle = self.throttle();
        match &result {
            Ok(_) => throttle.succeed(),
            Err(Error::WrongPassword | Error::WrongRecoveryKey) => {}
            Err(_) => throttle.void(),
        }
        result
    }

    fn throttle(&self) -> MutexGuard<'_, Throttle> {
        // A panic elsewhere cannot leave the counter half-written: keep using it.
        self.throttle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
