use super::pending::PendingVault;
use super::restore::Restore;
use super::slots::{self, Fresh};
use super::Core;
use super::Vault;
use crate::device::Provider;
use crate::env::Env;
use crate::error::Result;
use crate::format::{self, VaultBytes};
use crate::kdf::{self, KdfParams};
use crate::recovery::RecoveryKey;
use crate::store;
use std::path::{Path, PathBuf};

/// A vault file read and checked, still encrypted. Nothing in it can be read.
pub struct LockedVault {
    env: Env,
    path: PathBuf,
    file: VaultBytes,
}

impl LockedVault {
    /// Reads and checks the file. A damaged or tampered header is `Corrupt`.
    pub fn open(env: &Env, path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let bytes = store::read(&path)?;
        let file = format::parse(&bytes)?;
        Ok(LockedVault {
            env: env.clone(),
            path,
            file,
        })
    }

    pub(crate) fn from_parts(env: Env, path: PathBuf, file: VaultBytes) -> Self {
        LockedVault { env, path, file }
    }

    pub fn resume(&self, ticket: &[u8]) -> Result<(Vault, u64)> {
        let (key, expires) = super::trust::open(&self.env, &self.file.header, ticket)?;
        let core = Core::open(self.env.clone(), self.path.clone(), self.file.clone(), key)?;
        Ok((Vault::resumed(core), expires))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The device slot belongs to another computer: only `recover` can open it.
    pub fn needs_recovery(&self) -> bool {
        self.file.header.device_slot().id != self.env.device().id()
    }

    /// What this vault's device secret is sealed with.
    pub fn sealed_by(&self) -> Provider {
        self.file.header.device_slot().provider
    }

    pub fn kdf(&self) -> KdfParams {
        self.file.header.kdf.params()
    }

    /// Step 1 of opening: master password and this computer. Throttled.
    /// The result still needs the authenticator code.
    pub fn unlock(&self, password: &str) -> Result<PendingVault> {
        let vk = self
            .env
            .attempt(|| slots::open_device_slot(&self.env, &self.file.header, password))?;
        let core = Core::open(self.env.clone(), self.path.clone(), self.file.clone(), vk)?;
        Ok(PendingVault::new(core))
    }

    /// Opens the recovery slot with the master password and the recovery key,
    /// on any computer. Throttled. A new authenticator must be set up before
    /// the vault opens, and the vault key, the device secret and every slot are
    /// replaced when it does. The salt stays with the password.
    pub fn recover(&self, password: &str, recovery_key: &str) -> Result<Restore> {
        let key = RecoveryKey::parse(recovery_key)?;
        let vk = self
            .env
            .attempt(|| slots::open_recovery_slot(&self.file.header, password, &key))?;
        let core = Core::open(self.env.clone(), self.path.clone(), self.file.clone(), vk)?;
        let salt = self.file.header.kdf.salt.0;
        let fresh = Fresh::with_salt(password, salt, kdf::for_rotation(&self.kdf()))?;
        Restore::new(core, fresh, key)
    }
}
