use super::open::Vault;
use super::{Core, LockedVault, Rejected};
use crate::clock::MINUTE;
use crate::error::Error;

const WINDOW: u64 = 2 * MINUTE;
const TRIES: u8 = 5;

/// The password was right; the authenticator code is still missing.
/// Holds the decrypted vault but offers no way to read it.
pub struct PendingVault {
    core: Core,
    started_at: u64,
    wrong: u8,
}

impl PendingVault {
    pub(crate) fn new(core: Core) -> Self {
        let started_at = core.env.now();
        PendingVault {
            core,
            started_at,
            wrong: 0,
        }
    }

    /// Epoch ms after which the code step is over and the password is needed again.
    pub fn expires_at(&self) -> u64 {
        self.started_at + WINDOW
    }

    /// Step 2 of opening. Each code works once. Wrong codes count towards the same
    /// throttle as wrong passwords, and only a code that opens the vault clears it. Five
    /// wrong codes, or two minutes, and it is back to the password.
    ///
    /// The step is saved before the vault opens. A disk that refuses it does not keep
    /// anyone out: the step stays in memory and `Vault::save_failed` says so.
    pub fn verify_code(mut self, code: &str) -> Result<Vault, Rejected<PendingVault>> {
        let now = self.core.env.now();
        if now > self.expires_at() {
            return Err(Rejected::closed(Error::Expired));
        }
        let authenticator = match self.core.contents.authenticator(&self.core.session) {
            Ok(a) => a,
            Err(e) => return Err(Rejected::closed(e)),
        };
        let env = self.core.env.clone();
        let after = self.core.contents.last_step.max(env.spent_step());
        let checked = env.attempt_code(|| {
            authenticator
                .verify(code, after, now)
                .ok_or(Error::WrongCode { left: None })
        });
        match checked {
            Ok(step) => {
                env.spend_step(step);
                let kept = self.core.commit_or_keep(|c, _, _| {
                    c.last_step = step;
                    Ok(())
                });
                if let Err(e) = kept {
                    return Err(Rejected::retry(e, self));
                }
                env.unlocked();
                Ok(Vault::new(self.core, now))
            }
            Err(Error::WrongCode { .. }) => {
                self.wrong += 1;
                let left = TRIES - self.wrong;
                let error = Error::WrongCode { left: Some(left) };
                if left == 0 {
                    Err(Rejected::closed(error))
                } else {
                    Err(Rejected::retry(error, self))
                }
            }
            Err(e) => Err(Rejected::retry(e, self)),
        }
    }

    pub fn lock(self) -> LockedVault {
        self.core.lock()
    }
}
