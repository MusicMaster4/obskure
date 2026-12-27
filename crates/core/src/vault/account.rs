//! Master password, recovery key and authenticator changes.

use super::open::Vault;
use super::slots::Fresh;
use crate::error::{Error, Result};
use crate::kdf;
use crate::recovery::{RecoveryGroups, RecoveryKey};
use crate::strength::{self, MASTER_MIN_SCORE};
use crate::totp::Enrollment;

impl Vault {
    /// Needs the current password and a code. Replaces the vault key, the salt,
    /// the device secret and both slots, and deletes backups sealed under the old keys.
    pub fn change_master(&mut self, current: &str, next: &str, code: &str) -> Result<()> {
        self.usable()?;
        if strength::master_score(next) < MASTER_MIN_SCORE {
            return Err(Error::WeakPassword);
        }
        self.check_password(current)?;
        self.check_code(code)?;
        let fresh = Fresh::derive(next, kdf::for_rotation(&self.kdf()))?;
        let recovery = self.core.contents.recovery_key(&self.core.session)?;
        self.core.rotate(&fresh, &recovery, |_, _| Ok(()))
    }

    /// Replaces the recovery key; the old one stops working, backups included.
    /// Rotates every key like `change_master`. The groups are shown once.
    pub fn new_recovery_key(&mut self, password: &str, code: &str) -> Result<RecoveryGroups> {
        self.usable()?;
        self.check_password(password)?;
        self.check_code(code)?;
        let fresh = Fresh::derive(password, kdf::for_rotation(&self.kdf()))?;
        let key = RecoveryKey::generate()?;
        self.core
            .rotate(&fresh, &key, |c, session| c.set_recovery_key(session, &key))?;
        Ok(key.groups())
    }

    /// Starts replacing the authenticator, for a new phone. Needs the password and a
    /// code from the current one; without the phone, the recovery key is the way.
    pub fn reset_authenticator_begin(&mut self, password: &str, code: &str) -> Result<&Enrollment> {
        self.usable()?;
        self.check_password(password)?;
        self.check_code(code)?;
        Ok(self.enrolling.insert(Enrollment::generate()?))
    }

    /// Finishes with a code from the new authenticator. The old one stops working.
    pub fn reset_authenticator_confirm(&mut self, code: &str) -> Result<()> {
        self.usable()?;
        let now = self.core.env.now();
        let enrollment = self.enrolling.take().ok_or(Error::Expired)?;
        let Some(step) = enrollment.verify(code, 0, now) else {
            self.enrolling = Some(enrollment);
            return Err(Error::WrongCode { left: None });
        };
        let saved = self
            .core
            .commit(|c, session, _| c.set_authenticator(session, &enrollment, step));
        match saved {
            Ok(()) => self.core.env.new_authenticator(step),
            Err(_) => self.enrolling = Some(enrollment),
        }
        saved
    }
}
