//! Creating a vault: password, authenticator, recovery key, then the file.

use super::open::Vault;
use super::slots::{self, Fresh};
use super::{Core, Rejected};
use crate::crypto::random_array;
use crate::env::Env;
use crate::error::{Error, Result};
use crate::kdf::KdfParams;
use crate::keys::VaultKey;
use crate::payload::Contents;
use crate::recovery::{self, RecoveryKey, RecoveryKeyView};
use crate::sealed::Session;
use crate::strength::{self, MASTER_MIN_SCORE};
use crate::totp::Enrollment;
use std::path::PathBuf;

/// Onboarding, after the master password. The password itself is not kept:
/// its Argon2id key is derived here, with the salt of the new vault.
pub struct Setup {
    env: Env,
    fresh: Fresh,
    enrollment: Enrollment,
}

impl Setup {
    /// Refuses passwords below score 3. Slow: runs Argon2id.
    pub fn begin(env: &Env, password: &str) -> Result<Setup> {
        Self::begin_with(env, password, KdfParams::DEFAULT)
    }

    /// Same as `begin` with tiny Argon2 parameters. Test builds only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn begin_with_test_kdf(env: &Env, password: &str) -> Result<Setup> {
        Self::begin_with(env, password, crate::kdf::TEST_PARAMS)
    }

    fn begin_with(env: &Env, password: &str, params: KdfParams) -> Result<Setup> {
        if strength::master_score(password) < MASTER_MIN_SCORE {
            return Err(Error::WeakPassword);
        }
        let fresh = Fresh::derive(password, params)?;
        Ok(Setup {
            env: env.clone(),
            fresh,
            enrollment: Enrollment::generate()?,
        })
    }

    /// The authenticator to add to the phone.
    pub fn enrollment(&self) -> &Enrollment {
        &self.enrollment
    }

    /// A code from the phone proves it was added. Then the recovery key is made.
    pub fn confirm(self, code: &str) -> Result<SetupConfirmed, Rejected<Setup>> {
        let Some(step) = self.enrollment.verify(code, 0, self.env.now()) else {
            return Err(Rejected::retry(Error::WrongCode { left: None }, self));
        };
        let made = RecoveryKey::generate().and_then(|key| Ok((key, recovery::pick_two()?)));
        match made {
            Ok((key, ask)) => Ok(SetupConfirmed {
                setup: self,
                step,
                key,
                ask,
            }),
            Err(e) => Err(Rejected::retry(e, self)),
        }
    }
}

/// Onboarding, showing the recovery key and waiting for two of its groups.
pub struct SetupConfirmed {
    setup: Setup,
    step: u64,
    key: RecoveryKey,
    ask: [usize; 2],
}

impl SetupConfirmed {
    /// The groups to write down and the two indexes `finish` wants back.
    pub fn recovery_key(&self) -> RecoveryKeyView {
        RecoveryKeyView {
            groups: self.key.groups(),
            ask: self.ask,
        }
    }

    /// Checks the two groups, then writes the vault and leaves it open.
    /// Never replaces an existing file.
    pub fn finish(
        self,
        answers: [&str; 2],
        path: impl Into<PathBuf>,
    ) -> Result<Vault, Rejected<SetupConfirmed>> {
        let first = self.key.group_matches(self.ask[0], answers[0]);
        let second = self.key.group_matches(self.ask[1], answers[1]);
        if !(first & second) {
            return Err(Rejected::retry(Error::WrongAnswer, self));
        }
        match self.create(path.into()) {
            Ok(vault) => Ok(vault),
            Err(e) => Err(Rejected::retry(e, self)),
        }
    }

    fn create(&self, path: PathBuf) -> Result<Vault> {
        if path.exists() {
            return Err(Error::Invalid("vault exists"));
        }
        let env = self.setup.env.clone();
        let now = env.now();
        let vk = VaultKey::generate()?;
        let header = slots::build_header(&env, random_array()?, &self.setup.fresh, &vk, &self.key)?;
        let session = Session::new()?;
        let contents = Contents::new(&session, &self.setup.enrollment, self.step, &self.key, now)?;
        let mut core = Core::create(env, path, header, vk, session, contents);
        core.save()?;
        Ok(Vault::new(core, now))
    }
}
