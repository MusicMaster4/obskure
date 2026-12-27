//! Opening with the recovery key, on a new computer or after losing the phone.

use super::open::Vault;
use super::slots::Fresh;
use super::{Core, Rejected};
use crate::error::{Error, Result};
use crate::recovery::RecoveryKey;
use crate::totp::Enrollment;
use std::path::PathBuf;

/// The recovery slot opened. A new authenticator must be confirmed before
/// the vault opens; the old one is never asked for.
pub struct Restore {
    core: Core,
    fresh: Fresh,
    key: RecoveryKey,
    enrollment: Enrollment,
}

impl Restore {
    pub(super) fn new(core: Core, fresh: Fresh, key: RecoveryKey) -> Result<Restore> {
        Ok(Restore {
            core,
            fresh,
            key,
            enrollment: Enrollment::generate()?,
        })
    }

    /// The new authenticator to add to the phone.
    pub fn enrollment(&self) -> &Enrollment {
        &self.enrollment
    }

    /// With a code from the new authenticator, replaces every key, seals a new
    /// device secret on this computer, and writes the vault to `dest`.
    /// The recovery key stays the same.
    pub fn confirm(
        mut self,
        code: &str,
        dest: impl Into<PathBuf>,
    ) -> Result<Vault, Rejected<Restore>> {
        let now = self.core.env.now();
        let Some(step) = self.enrollment.verify(code, 0, now) else {
            return Err(Rejected::retry(Error::WrongCode { left: None }, self));
        };
        let source = std::mem::replace(&mut self.core.path, dest.into());
        let enrollment = &self.enrollment;
        let result = self.core.rotate(&self.fresh, &self.key, |c, session| {
            c.set_authenticator(session, enrollment, step)
        });
        match result {
            Ok(()) => {
                self.core.env.new_authenticator(step);
                self.core.env.unlocked();
                Ok(Vault::new(self.core, now))
            }
            Err(e) => {
                self.core.path = source;
                Err(Rejected::retry(e, self))
            }
        }
    }
}
