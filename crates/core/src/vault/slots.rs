//! Key slots: deriving the slot keys and wrapping the vault key in them.

use crate::crypto::{argon2id, open, random_array, seal, NONCE_LEN};
use crate::device::{DeviceError, MAX_ID_LEN, MAX_SEALED_LEN};
use crate::env::Env;
use crate::error::{Error, Result};
use crate::format::{Blob, Bytes, Header, Kdf, Slot, ID_LEN, SALT_LEN, VERSION};
use crate::kdf::KdfParams;
use crate::keys::{DeviceSecret, Kek, PasswordKey, VaultKey};
use crate::recovery::RecoveryKey;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

const DEVICE_INFO: &[u8] = b"obskure/v1/device";
const RECOVERY_INFO: &[u8] = b"obskure/v1/recovery";
const MAX_PASSWORD: usize = 1024;
// NFKC grows text by at most 18 code points per code point (UAX #15).
const NFKC_GROWTH: usize = 18;

/// A password key with a salt of its own, ready to build new slots.
pub(crate) struct Fresh {
    pub salt: [u8; SALT_LEN],
    pub params: KdfParams,
    pub pk: PasswordKey,
}

impl Fresh {
    pub(crate) fn derive(password: &str, params: KdfParams) -> Result<Fresh> {
        Self::with_salt(password, random_array()?, params)
    }

    /// Same password, same salt: what a restore uses, so the backups it finds, which open
    /// with that password already, are not taken for ones a key change left behind.
    pub(crate) fn with_salt(
        password: &str,
        salt: [u8; SALT_LEN],
        params: KdfParams,
    ) -> Result<Fresh> {
        let pk = password_key(password, &salt, &params)?;
        Ok(Fresh { salt, params, pk })
    }
}

pub(crate) fn password_key(password: &str, salt: &[u8], params: &KdfParams) -> Result<PasswordKey> {
    if password.len() > MAX_PASSWORD {
        return Err(Error::Invalid("password length"));
    }
    let mut normalized = Zeroizing::new(String::with_capacity(password.len() * NFKC_GROWTH * 4));
    normalized.extend(password.nfkc());
    let mut pk = PasswordKey::zeroed();
    argon2id(normalized.as_bytes(), salt, params, pk.expose_mut())?;
    Ok(pk)
}

fn device_aad(vault_id: &[u8], device_id: &str) -> Vec<u8> {
    [
        b"obskure/v1/slot/device\0".as_slice(),
        vault_id,
        device_id.as_bytes(),
    ]
    .concat()
}

fn recovery_aad(vault_id: &[u8]) -> Vec<u8> {
    [b"obskure/v1/slot/recovery\0".as_slice(), vault_id].concat()
}

fn unwrap(kek: &Kek, nonce: &[u8; NONCE_LEN], aad: &[u8], wrapped: &[u8]) -> Option<VaultKey> {
    let plain = open(kek.expose(), nonce, aad, wrapped)?;
    let bytes: &[u8; 32] = plain.as_slice().try_into().ok()?;
    Some(VaultKey::from_bytes(bytes))
}

/// A header with a fresh device secret sealed by this computer, and both slots
/// wrapping `vk`. The payload nonce is filled in when saving.
pub(crate) fn build_header(
    env: &Env,
    vault_id: [u8; ID_LEN],
    fresh: &Fresh,
    vk: &VaultKey,
    recovery: &RecoveryKey,
) -> Result<Header> {
    let device = env.device();
    let device_id = device.id();
    if device_id.is_empty() || device_id.len() > MAX_ID_LEN {
        return Err(Error::Device);
    }
    let secret = DeviceSecret::generate()?;
    let sealed = device.seal(&secret).map_err(|_| Error::Device)?;
    if sealed.is_empty() || sealed.len() > MAX_SEALED_LEN {
        return Err(Error::Device);
    }
    let device_kek = Kek::derive(&fresh.pk, secret.expose(), &vault_id, DEVICE_INFO)?;
    let device_nonce: [u8; NONCE_LEN] = random_array()?;
    let device_wrapped = seal(
        device_kek.expose(),
        &device_nonce,
        &device_aad(&vault_id, &device_id),
        vk.expose(),
    )?;
    let recovery_kek = Kek::derive(&fresh.pk, recovery.bytes(), &vault_id, RECOVERY_INFO)?;
    let recovery_nonce: [u8; NONCE_LEN] = random_array()?;
    let recovery_wrapped = seal(
        recovery_kek.expose(),
        &recovery_nonce,
        &recovery_aad(&vault_id),
        vk.expose(),
    )?;
    let wrapped = |w: Vec<u8>| w.try_into().map(Bytes).map_err(|_| Error::Corrupt);
    Ok(Header {
        v: VERSION,
        vault_id: Bytes(vault_id),
        kdf: Kdf {
            alg: "argon2id".into(),
            m: fresh.params.m_kib,
            t: fresh.params.t,
            p: fresh.params.p,
            salt: Bytes(fresh.salt),
        },
        slots: vec![
            Slot::Device {
                id: device_id,
                provider: device.provider(),
                sealed: Blob(sealed),
                nonce: Bytes(device_nonce),
                wrapped: wrapped(device_wrapped)?,
            },
            Slot::Recovery {
                nonce: Bytes(recovery_nonce),
                wrapped: wrapped(recovery_wrapped)?,
            },
        ],
        nonce: Bytes([0; NONCE_LEN]),
    })
}

/// The device slot: needs this computer and the master password.
pub(crate) fn open_device_slot(env: &Env, header: &Header, password: &str) -> Result<VaultKey> {
    let slot = header.device_slot();
    let device = env.device();
    if slot.id != device.id() {
        return Err(Error::NeedsRecovery);
    }
    let secret = device.unseal(slot.sealed).map_err(|e| match e {
        DeviceError::NotHere => Error::NeedsRecovery,
        DeviceError::Unavailable => Error::Device,
    })?;
    let pk = password_key(password, &header.kdf.salt.0, &header.kdf.params())?;
    let kek = Kek::derive(&pk, secret.expose(), &header.vault_id.0, DEVICE_INFO)?;
    unwrap(
        &kek,
        slot.nonce,
        &device_aad(&header.vault_id.0, slot.id),
        slot.wrapped,
    )
    .ok_or(Error::WrongPassword)
}

/// The recovery slot: works on any computer with the master password and the recovery key.
pub(crate) fn open_recovery_slot(
    header: &Header,
    password: &str,
    recovery: &RecoveryKey,
) -> Result<VaultKey> {
    let slot = header.recovery_slot();
    let pk = password_key(password, &header.kdf.salt.0, &header.kdf.params())?;
    let kek = Kek::derive(&pk, recovery.bytes(), &header.vault_id.0, RECOVERY_INFO)?;
    unwrap(
        &kek,
        slot.nonce,
        &recovery_aad(&header.vault_id.0),
        slot.wrapped,
    )
    .ok_or(Error::WrongRecoveryKey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;
    use crate::device::MemoryDevice;
    use crate::kdf::TEST_PARAMS;
    use std::sync::Arc;

    #[test]
    fn nfkc_makes_equivalent_passwords_equal() {
        let salt = [1u8; 32];
        let composed = password_key("caf\u{e9} \u{fb01}sh", &salt, &TEST_PARAMS).unwrap();
        let decomposed = password_key("cafe\u{301} fish", &salt, &TEST_PARAMS).unwrap();
        assert_eq!(composed.expose(), decomposed.expose());
        let other = password_key("cafe fish", &salt, &TEST_PARAMS).unwrap();
        assert_ne!(composed.expose(), other.expose());
        assert!(password_key(&"a".repeat(MAX_PASSWORD + 1), &salt, &TEST_PARAMS).is_err());
    }

    #[test]
    fn slots_open_only_with_the_right_secrets() {
        let env = Env::new(
            Arc::new(MemoryDevice::new("pc")),
            Arc::new(ManualClock::new(0)),
        );
        let fresh = Fresh::derive("pw", TEST_PARAMS).unwrap();
        let vk = VaultKey::generate().unwrap();
        let rk = RecoveryKey::generate().unwrap();
        let header = build_header(&env, [7; ID_LEN], &fresh, &vk, &rk).unwrap();
        header.validate().unwrap();
        assert_eq!(
            open_device_slot(&env, &header, "pw").unwrap().expose(),
            vk.expose()
        );
        assert_eq!(
            open_device_slot(&env, &header, "pW").err(),
            Some(Error::WrongPassword)
        );
        assert_eq!(
            open_recovery_slot(&header, "pw", &rk).unwrap().expose(),
            vk.expose()
        );
        assert_eq!(
            open_recovery_slot(&header, "pw", &RecoveryKey::generate().unwrap()).err(),
            Some(Error::WrongRecoveryKey)
        );
        assert_eq!(
            open_recovery_slot(&header, "px", &rk).err(),
            Some(Error::WrongRecoveryKey)
        );

        let same_name = Env::new(
            Arc::new(MemoryDevice::new("pc")),
            Arc::new(ManualClock::new(0)),
        );
        assert_eq!(
            open_device_slot(&same_name, &header, "pw").err(),
            Some(Error::NeedsRecovery)
        );
        let other = Env::new(
            Arc::new(MemoryDevice::new("laptop")),
            Arc::new(ManualClock::new(0)),
        );
        assert_eq!(
            open_device_slot(&other, &header, "pw").err(),
            Some(Error::NeedsRecovery)
        );
    }
}
