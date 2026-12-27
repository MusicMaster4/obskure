//! The fallback without a usable TPM: DPAPI in user scope. The extra entropy is a
//! constant in this source, so it only stops tools that call DPAPI without it. Any
//! program running as this user that passes the constant can open the blob.

use super::hex;
use obskure_core::{DeviceError, DeviceKey, DeviceSecret, Provider};
use sha2::{Digest, Sha256};
use std::io;
use windows::core::w;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use winreg::RegKey;
use zeroize::{Zeroize, Zeroizing};

const ENTROPY: &[u8; 32] = b"obskure/v1/device/dpapi-entropy!";

pub struct DpapiDevice {
    id: String,
}

impl DpapiDevice {
    /// The id names this user on this computer, since DPAPI keys belong to both.
    pub fn new() -> io::Result<DpapiDevice> {
        let sid = obskure_bridge::pipe::current_user_sid()?;
        let machine: String = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(
                r"SOFTWARE\Microsoft\Cryptography",
                KEY_READ | KEY_WOW64_64KEY,
            )?
            .get_value("MachineGuid")?;
        let digest = Sha256::new()
            .chain_update(b"obskure dpapi v1\0")
            .chain_update(sid.as_bytes())
            .chain_update(b"\0")
            .chain_update(machine.as_bytes())
            .finalize();
        Ok(DpapiDevice {
            id: format!("dpapi:{}", hex(&digest[..16])),
        })
    }
}

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    }
}

/// Copies a blob DPAPI allocated, wipes it and frees it.
fn take(out: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
    if out.pbData.is_null() {
        return Zeroizing::new(Vec::new());
    }
    // SAFETY: DPAPI returned `cbData` bytes at `pbData`, allocated with LocalAlloc.
    let data = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
    let copy = Zeroizing::new(data.to_vec());
    data.zeroize();
    // SAFETY: freed once, with the allocator DPAPI used.
    unsafe { LocalFree(Some(HLOCAL(out.pbData.cast()))) };
    copy
}

impl DeviceKey for DpapiDevice {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn provider(&self) -> Provider {
        Provider::Dpapi
    }

    fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
        let input = blob(secret.expose());
        let entropy = blob(ENTROPY);
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: the input blobs point at live memory for the duration of the call.
        unsafe {
            CryptProtectData(
                &input,
                w!("Obskure"),
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|_| DeviceError::Unavailable)?;
        Ok(take(out).to_vec())
    }

    fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
        let input = blob(sealed);
        let entropy = blob(ENTROPY);
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as in `seal`.
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|_| DeviceError::NotHere)?;
        DeviceSecret::from_slice(&take(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_unseal_round_trip() {
        let device = DpapiDevice::new().unwrap();
        assert!(device.id().starts_with("dpapi:") && device.id().len() == 38);
        assert_eq!(DpapiDevice::new().unwrap().id(), device.id(), "stable");
        let secret = DeviceSecret::from_slice(&[9u8; 32]).unwrap();
        let sealed = device.seal(&secret).unwrap();
        assert!(!sealed.windows(32).any(|w| w == [9u8; 32]));
        assert_eq!(device.unseal(&sealed).unwrap().expose(), &[9u8; 32]);

        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert_eq!(device.unseal(&tampered).err(), Some(DeviceError::NotHere));
        assert_eq!(device.unseal(b"junk").err(), Some(DeviceError::NotHere));
    }

    #[test]
    fn entropy_is_required() {
        let device = DpapiDevice::new().unwrap();
        let sealed = device
            .seal(&DeviceSecret::from_slice(&[1u8; 32]).unwrap())
            .unwrap();
        let input = blob(&sealed);
        let mut out = CRYPT_INTEGER_BLOB::default();
        // Another program for the same user, without our entropy.
        let plain = unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        assert!(plain.is_err());
        take(out);
    }
}
