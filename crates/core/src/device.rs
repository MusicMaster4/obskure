//! The device slot's sealing key. The TPM and DPAPI implementations live in the app.

use crate::keys::DeviceSecret;
use serde::{Deserialize, Serialize};

/// What the device secret is sealed with. Serializes as `"tpm"` or `"dpapi"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Tpm,
    Dpapi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DeviceError {
    /// The blob was not sealed by this computer's key, or the key is gone.
    /// The vault then needs the recovery key.
    #[error("sealed on another computer")]
    NotHere,
    /// The key exists but could not be used right now.
    #[error("device key unavailable")]
    Unavailable,
}

/// Seals the 256-bit device secret so only this computer can unseal it.
///
/// `id` names the sealing key and is stored in the slot in clear, so a vault
/// from another computer is recognised before any password is tried.
pub trait DeviceKey: Send + Sync {
    fn id(&self) -> String;
    fn provider(&self) -> Provider;
    fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError>;
    fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError>;
}

pub(crate) const MAX_ID_LEN: usize = 256;
pub(crate) const MAX_SEALED_LEN: usize = 4096;

#[cfg(any(test, feature = "test-support"))]
pub use memory::MemoryDevice;

#[cfg(any(test, feature = "test-support"))]
mod memory {
    use super::*;
    use crate::crypto::{open, random_array, seal};

    /// A computer that only lives in memory. Two instances are two computers.
    /// Test builds only: a vault sealed by it cannot be opened after a restart.
    pub struct MemoryDevice {
        id: String,
        key: [u8; 32],
        provider: Provider,
    }

    impl MemoryDevice {
        pub fn new(id: &str) -> Self {
            MemoryDevice {
                id: id.to_owned(),
                key: random_array().expect("random"),
                provider: Provider::Tpm,
            }
        }

        pub fn with_provider(id: &str, provider: Provider) -> Self {
            MemoryDevice {
                provider,
                ..Self::new(id)
            }
        }
    }

    impl DeviceKey for MemoryDevice {
        fn id(&self) -> String {
            self.id.clone()
        }

        fn provider(&self) -> Provider {
            self.provider
        }

        fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
            let nonce: [u8; 24] = random_array().map_err(|_| DeviceError::Unavailable)?;
            let mut out = nonce.to_vec();
            out.extend(
                seal(&self.key, &nonce, b"memory device", secret.expose())
                    .map_err(|_| DeviceError::Unavailable)?,
            );
            Ok(out)
        }

        fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
            let (nonce, body) = sealed.split_at_checked(24).ok_or(DeviceError::NotHere)?;
            let nonce: &[u8; 24] = nonce.try_into().map_err(|_| DeviceError::NotHere)?;
            let plain =
                open(&self.key, nonce, b"memory device", body).ok_or(DeviceError::NotHere)?;
            DeviceSecret::from_slice(&plain)
        }
    }
}

#[cfg(all(feature = "test-support", not(debug_assertions)))]
compile_error!("the test-support feature weakens the KDF and must never reach a release build");
