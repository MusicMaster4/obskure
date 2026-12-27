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

    /// Step 2 of opening. Each code works once; its step is saved before the
    /// vault opens. Five wrong codes, or two minutes, and it is back to the password.
    pub fn verify_code(mut self, code: &str) -> Result<Vault, Rejected<PendingVault>> {
        let now = self.core.env.now();
        if now > self.expires_at() {
            return Err(Rejected::closed(Error::Expired));
        }
        let authenticator = match self.core.contents.authenticator(&self.core.session) {
            Ok(a) => a,
            Err(e) => return Err(Rejected::closed(e)),
        };
        match authenticator.verify(code, self.core.contents.last_step, now) {
            Some(step) => match self.core.commit(|c, _, _| {
                c.last_step = step;
                Ok(())
            }) {
                Ok(()) => Ok(Vault::new(self.core, now)),
                Err(e) => Err(Rejected::retry(e, self)),
            },
            None => {
                self.wrong += 1;
                let left = TRIES - self.wrong;
                let error = Error::WrongCode { left: Some(left) };
                if left == 0 {
                    Err(Rejected::closed(error))
                } else {
                    Err(Rejected::retry(error, self))
                }
            }
        }
    }

    pub fn lock(self) -> LockedVault {
        self.core.lock()
    }
}
