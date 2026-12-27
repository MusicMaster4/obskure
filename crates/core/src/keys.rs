//! Typed secret keys. None of them implement `Debug`, `Clone` or `Serialize`,
//! and all of them wipe themselves when dropped.

use crate::crypto::fill_random;
use crate::device::DeviceError;
use crate::error::{Error, Result};
use crate::memlock::Locked;
use zeroize::Zeroizing;

/// The random key that encrypts the payload (`VK`).
pub(crate) struct VaultKey(Locked<32>);

impl VaultKey {
    pub(crate) fn generate() -> Result<Self> {
        let mut key = Locked::zeroed();
        fill_random(key.bytes_mut())?;
        Ok(VaultKey(key))
    }

    pub(crate) fn from_bytes(bytes: &[u8; 32]) -> Self {
        VaultKey(Locked::from_slice(bytes))
    }

    pub(crate) fn expose(&self) -> &[u8; 32] {
        self.0.bytes()
    }
}

/// Argon2id of the master password (`PK`).
pub(crate) struct PasswordKey(Locked<32>);

impl PasswordKey {
    pub(crate) fn zeroed() -> Self {
        PasswordKey(Locked::zeroed())
    }

    pub(crate) fn expose(&self) -> &[u8; 32] {
        self.0.bytes()
    }

    pub(crate) fn expose_mut(&mut self) -> &mut [u8; 32] {
        self.0.bytes_mut()
    }
}

/// A key-encryption key for one slot.
pub(crate) struct Kek(Zeroizing<[u8; 32]>);

impl Kek {
    pub(crate) fn derive(
        pk: &PasswordKey,
        second: &[u8],
        salt: &[u8],
        info: &[u8],
    ) -> Result<Self> {
        let mut ikm = Zeroizing::new(Vec::with_capacity(32 + second.len()));
        ikm.extend_from_slice(pk.expose());
        ikm.extend_from_slice(second);
        let mut out = Zeroizing::new([0u8; 32]);
        crate::crypto::hkdf_sha256(&ikm, salt, info, out.as_mut())?;
        Ok(Kek(out))
    }

    pub(crate) fn expose(&self) -> &[u8; 32] {
        &self.0
    }
}

/// 256 random bits that only this computer can unseal, through its TPM or DPAPI.
pub struct DeviceSecret(Zeroizing<[u8; 32]>);

impl DeviceSecret {
    pub(crate) fn generate() -> Result<Self> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        fill_random(bytes.as_mut())?;
        Ok(DeviceSecret(bytes))
    }

    /// For `DeviceKey::unseal`: anything but exactly 32 bytes is refused.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, DeviceError> {
        let array: &[u8; 32] = bytes.try_into().map_err(|_| DeviceError::Unavailable)?;
        Ok(DeviceSecret(Zeroizing::new(*array)))
    }

    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }
}

/// The key a paired extension shares with the app (`K` in `docs/PROTOCOL.md`).
pub struct PairingKey(Zeroizing<[u8; 32]>);

impl PairingKey {
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let array: &[u8; 32] = bytes
            .try_into()
            .map_err(|_| Error::Invalid("pairing key"))?;
        Ok(PairingKey(Zeroizing::new(*array)))
    }

    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }
}
