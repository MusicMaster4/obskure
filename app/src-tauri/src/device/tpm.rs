//! The device key in the TPM: a non-exportable RSA-2048 key in the Microsoft Platform
//! Crypto Provider. The device secret is encrypted to it with OAEP-SHA256, and only
//! this TPM can decrypt it.

use super::hex;
use obskure_core::{DeviceError, DeviceKey, DeviceSecret, Provider};
use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::sync::Mutex;
use windows::core::{HRESULT, HSTRING};
use windows::Win32::Foundation::{
    NTE_BAD_DATA, NTE_BAD_KEY, NTE_BAD_KEYSET, NTE_INVALID_PARAMETER, NTE_NO_KEY,
    TBS_E_SERVICE_DISABLED, TBS_E_TPM_NOT_FOUND,
};
use windows::Win32::Security::Cryptography::{
    NCryptCreatePersistedKey, NCryptDecrypt, NCryptDeleteKey, NCryptEncrypt, NCryptExportKey,
    NCryptFinalizeKey, NCryptFreeObject, NCryptOpenKey, NCryptOpenStorageProvider,
    NCryptSetProperty, BCRYPT_OAEP_PADDING_INFO, BCRYPT_RSAPUBLIC_BLOB, BCRYPT_RSA_ALGORITHM,
    BCRYPT_SHA256_ALGORITHM, CERT_KEY_SPEC, MS_PLATFORM_CRYPTO_PROVIDER, NCRYPT_ALLOW_DECRYPT_FLAG,
    NCRYPT_EXPORT_POLICY_PROPERTY, NCRYPT_FLAGS, NCRYPT_HANDLE, NCRYPT_KEY_HANDLE,
    NCRYPT_KEY_USAGE_PROPERTY, NCRYPT_LENGTH_PROPERTY, NCRYPT_PAD_OAEP_FLAG, NCRYPT_PROV_HANDLE,
    NCRYPT_SILENT_FLAG,
};
use windows::Win32::System::TpmBaseServices::{
    Tbsi_GetDeviceInfo, TPM_DEVICE_INFO, TPM_VERSION_20,
};
use zeroize::Zeroizing;

const KEY_BITS: u32 = 2048;

struct Prov(NCRYPT_PROV_HANDLE);

impl Drop for Prov {
    fn drop(&mut self) {
        // SAFETY: a provider handle we opened and own.
        let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(self.0 .0)) };
    }
}

struct Key(NCRYPT_KEY_HANDLE);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key handle we opened and own.
        let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(self.0 .0)) };
    }
}

impl Key {
    fn handle(&self) -> NCRYPT_HANDLE {
        NCRYPT_HANDLE(self.0 .0)
    }
}

fn provider() -> windows::core::Result<Prov> {
    let mut handle = NCRYPT_PROV_HANDLE::default();
    // SAFETY: `handle` receives a new provider handle, owned right after.
    unsafe { NCryptOpenStorageProvider(&mut handle, MS_PLATFORM_CRYPTO_PROVIDER, 0) }?;
    Ok(Prov(handle))
}

fn open_key(prov: &Prov, name: &str) -> windows::core::Result<Option<Key>> {
    let mut handle = NCRYPT_KEY_HANDLE::default();
    let name = HSTRING::from(name);
    // SAFETY: `handle` receives a new key handle, owned right after.
    let opened = unsafe {
        NCryptOpenKey(
            prov.0,
            &mut handle,
            &name,
            CERT_KEY_SPEC(0),
            NCRYPT_SILENT_FLAG,
        )
    };
    match opened {
        Ok(()) => Ok(Some(Key(handle))),
        Err(e) if e.code() == NTE_BAD_KEYSET => Ok(None),
        Err(e) => Err(e),
    }
}

fn set_u32(key: &Key, property: windows::core::PCWSTR, value: u32) -> windows::core::Result<()> {
    // SAFETY: the key handle is live; the value is a 4-byte DWORD as the property expects.
    unsafe {
        NCryptSetProperty(
            key.handle(),
            property,
            &value.to_le_bytes(),
            NCRYPT_SILENT_FLAG,
        )
    }
}

fn create_key(prov: &Prov, name: &str) -> windows::core::Result<Key> {
    let mut handle = NCRYPT_KEY_HANDLE::default();
    let name = HSTRING::from(name);
    // SAFETY: `handle` receives a new key handle, owned right after.
    unsafe {
        NCryptCreatePersistedKey(
            prov.0,
            &mut handle,
            BCRYPT_RSA_ALGORITHM,
            &name,
            CERT_KEY_SPEC(0),
            NCRYPT_FLAGS(0),
        )
    }?;
    let key = Key(handle);
    set_u32(&key, NCRYPT_LENGTH_PROPERTY, KEY_BITS)?;
    set_u32(&key, NCRYPT_KEY_USAGE_PROPERTY, NCRYPT_ALLOW_DECRYPT_FLAG)?;
    // The platform provider never exports private keys; say so anyway.
    set_u32(&key, NCRYPT_EXPORT_POLICY_PROPERTY, 0)?;
    // SAFETY: the key handle is live and not finalized yet.
    unsafe { NCryptFinalizeKey(key.0, NCRYPT_SILENT_FLAG) }?;
    Ok(key)
}

fn public_blob(key: &Key) -> windows::core::Result<Vec<u8>> {
    let mut len = 0u32;
    // SAFETY: a size query with no output buffer, then a call with a buffer of that size.
    unsafe {
        NCryptExportKey(
            key.0,
            None,
            BCRYPT_RSAPUBLIC_BLOB,
            None,
            None,
            &mut len,
            NCRYPT_SILENT_FLAG,
        )
    }?;
    let mut out = vec![0u8; len as usize];
    unsafe {
        NCryptExportKey(
            key.0,
            None,
            BCRYPT_RSAPUBLIC_BLOB,
            None,
            Some(&mut out),
            &mut len,
            NCRYPT_SILENT_FLAG,
        )
    }?;
    out.truncate(len as usize);
    Ok(out)
}

fn oaep() -> BCRYPT_OAEP_PADDING_INFO {
    BCRYPT_OAEP_PADDING_INFO {
        pszAlgId: BCRYPT_SHA256_ALGORITHM,
        pbLabel: std::ptr::null_mut(),
        cbLabel: 0,
    }
}

/// From the TPM itself, for a blob sealed by another key: `TPM_RC_VALUE` when OAEP
/// decoding fails, `TPM_RC_SIZE` when the blob is larger than this key's modulus. The
/// parameter and handle number bits vary with the command, so they are masked off.
const TPM_RC_VALUE: i32 = 0x8028_0084_u32 as i32;
const TPM_RC_SIZE: i32 = 0x8028_0095_u32 as i32;
const TPM_RC_NUMBER_BITS: i32 = 0x0F40;

/// Errors that mean this key cannot open the blob at all, as opposed to a busy TPM.
fn not_here(code: HRESULT) -> bool {
    [
        NTE_BAD_DATA,
        NTE_BAD_KEY,
        NTE_BAD_KEYSET,
        NTE_INVALID_PARAMETER,
        NTE_NO_KEY,
    ]
    .contains(&code)
        || [TPM_RC_VALUE, TPM_RC_SIZE].contains(&(code.0 & !TPM_RC_NUMBER_BITS))
}

/// Whether this computer has a TPM the platform provider can use, a TPM 2.0. Only a clear
/// answer counts as none: no TPM, a TPM 1.2, or TPM services turned off. Any other error
/// (a service still starting, say) means there is one, to be tried again later.
pub fn present() -> bool {
    let mut info = TPM_DEVICE_INFO::default();
    // SAFETY: `info` is a TPM_DEVICE_INFO and the size says so.
    let code = unsafe {
        Tbsi_GetDeviceInfo(
            std::mem::size_of::<TPM_DEVICE_INFO>() as u32,
            (&mut info as *mut TPM_DEVICE_INFO).cast(),
        )
    };
    usable(code, info.tpmVersion)
}

fn usable(code: u32, version: u32) -> bool {
    const SUCCESS: u32 = 0;
    match code {
        SUCCESS => version == TPM_VERSION_20,
        c if c == TBS_E_TPM_NOT_FOUND.0 as u32 || c == TBS_E_SERVICE_DISABLED.0 as u32 => false,
        _ => true,
    }
}

/// A TPM key, opened once and used for the life of the process.
pub struct TpmDevice {
    // NCrypt handles may be used from any thread; the lock keeps TPM calls one at a time.
    key: Mutex<Key>,
    id: String,
}

// SAFETY: the handle is an opaque NCrypt handle, usable from any thread, and every use
// goes through the mutex.
unsafe impl Send for TpmDevice {}
unsafe impl Sync for TpmDevice {}

impl TpmDevice {
    /// Opens the key called `name`, creating it if it does not exist. Creating an RSA
    /// key in a TPM can take several seconds.
    pub fn open_or_create(name: &str) -> windows::core::Result<TpmDevice> {
        let prov = provider()?;
        let key = match open_key(&prov, name)? {
            Some(key) => key,
            None => create_key(&prov, name)?,
        };
        let id = format!("tpm:{}", hex(&Sha256::digest(public_blob(&key)?)[..16]));
        let device = TpmDevice {
            key: Mutex::new(key),
            id,
        };
        // A key that cannot do one round trip is no use; better to know now.
        let probe = DeviceSecret::from_slice(&[0x5a; 32]).map_err(|_| HRESULT(-1))?;
        let sealed = device.encrypt(probe.expose())?;
        if device.decrypt(&sealed)?.as_slice() != probe.expose() {
            return Err(windows::core::Error::from(NTE_BAD_DATA));
        }
        Ok(device)
    }

    /// Deletes the key called `name`. True if it existed.
    pub fn delete(name: &str) -> windows::core::Result<bool> {
        let prov = provider()?;
        let Some(key) = open_key(&prov, name)? else {
            return Ok(false);
        };
        let raw = key.0;
        // NCryptDeleteKey frees the handle itself.
        std::mem::forget(key);
        // SAFETY: a live key handle, consumed by the call. The platform provider refuses
        // NCRYPT_SILENT_FLAG here.
        unsafe { NCryptDeleteKey(raw, 0) }?;
        Ok(true)
    }

    fn encrypt(&self, plain: &[u8]) -> windows::core::Result<Vec<u8>> {
        let key = self.key.lock().unwrap_or_else(|p| p.into_inner());
        let padding = oaep();
        let info = Some(&padding as *const BCRYPT_OAEP_PADDING_INFO as *const c_void);
        let mut len = 0u32;
        // SAFETY: `padding` outlives both calls; the second gets a buffer of the queried size.
        unsafe {
            NCryptEncrypt(
                key.0,
                Some(plain),
                info,
                None,
                &mut len,
                NCRYPT_PAD_OAEP_FLAG,
            )
        }?;
        let mut out = vec![0u8; len as usize];
        unsafe {
            NCryptEncrypt(
                key.0,
                Some(plain),
                info,
                Some(&mut out),
                &mut len,
                NCRYPT_PAD_OAEP_FLAG,
            )
        }?;
        out.truncate(len as usize);
        Ok(out)
    }

    fn decrypt(&self, sealed: &[u8]) -> windows::core::Result<Zeroizing<Vec<u8>>> {
        let key = self.key.lock().unwrap_or_else(|p| p.into_inner());
        let padding = oaep();
        let info = Some(&padding as *const BCRYPT_OAEP_PADDING_INFO as *const c_void);
        let flags = NCRYPT_PAD_OAEP_FLAG | NCRYPT_SILENT_FLAG;
        let mut out = Zeroizing::new(vec![0u8; (KEY_BITS / 8) as usize]);
        let mut len = 0u32;
        // SAFETY: `padding` outlives the call; `out` is as large as the modulus.
        unsafe { NCryptDecrypt(key.0, Some(sealed), info, Some(&mut out), &mut len, flags) }?;
        out.truncate(len as usize);
        Ok(out)
    }
}

impl DeviceKey for TpmDevice {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn provider(&self) -> Provider {
        Provider::Tpm
    }

    fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
        self.encrypt(secret.expose())
            .map_err(|_| DeviceError::Unavailable)
    }

    fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
        if sealed.len() != (KEY_BITS / 8) as usize {
            return Err(DeviceError::NotHere);
        }
        match self.decrypt(sealed) {
            Ok(plain) => DeviceSecret::from_slice(&plain),
            Err(e) if not_here(e.code()) => Err(DeviceError::NotHere),
            Err(_) => Err(DeviceError::Unavailable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs on this computer's TPM with a key of its own, deleted at the end.
    #[test]
    fn seal_unseal_on_this_tpm() {
        if !present() {
            eprintln!("no TPM: skipped");
            return;
        }
        let name = format!(
            "Obskure Test {} {}",
            std::process::id(),
            super::super::hex(&rand4())
        );
        struct Cleanup<'a>(&'a str);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = TpmDevice::delete(self.0);
            }
        }
        let _cleanup = Cleanup(&name);

        let device = TpmDevice::open_or_create(&name).expect("create TPM key");
        assert!(device.id().starts_with("tpm:") && device.id().len() == 36);
        let secret = DeviceSecret::from_slice(&[7u8; 32]).unwrap();
        let sealed = device.seal(&secret).unwrap();
        assert_eq!(sealed.len(), 256);
        assert!(!sealed.windows(32).any(|w| w == [7u8; 32]));
        assert_eq!(device.unseal(&sealed).unwrap().expose(), &[7u8; 32]);
        // OAEP is randomised: the same secret seals differently each time.
        assert_ne!(device.seal(&secret).unwrap(), sealed);

        let mut tampered = sealed.clone();
        tampered[100] ^= 1;
        assert_eq!(device.unseal(&tampered).err(), Some(DeviceError::NotHere));
        assert_eq!(
            device.unseal(&sealed[..255]).err(),
            Some(DeviceError::NotHere)
        );

        // Opening again finds the same key, so the same id.
        let again = TpmDevice::open_or_create(&name).unwrap();
        assert_eq!(again.id(), device.id());
        assert_eq!(again.unseal(&sealed).unwrap().expose(), &[7u8; 32]);
        drop((device, again));

        assert!(TpmDevice::delete(&name).unwrap());
        assert!(!TpmDevice::delete(&name).unwrap(), "gone after delete");
        // A new key under the same name cannot open the old blob.
        let fresh = TpmDevice::open_or_create(&name).unwrap();
        assert_eq!(fresh.unseal(&sealed).err(), Some(DeviceError::NotHere));
    }

    #[test]
    fn foreign_blob_errors_mean_not_here() {
        assert!(not_here(HRESULT(TPM_RC_VALUE)));
        assert!(
            not_here(HRESULT(TPM_RC_SIZE)),
            "a blob above this key's modulus"
        );
        assert!(
            not_here(HRESULT(0x8028_01D5_u32 as i32)),
            "size, with a parameter number"
        );
        assert!(
            not_here(HRESULT(0x8028_01C4_u32 as i32)),
            "with a parameter number"
        );
        // TPM_RC_LOCKOUT and a TBS error are a busy TPM, not a foreign blob.
        assert!(!not_here(HRESULT(0x8028_0921_u32 as i32)));
        assert!(!not_here(HRESULT(0x8028_4001_u32 as i32)));
    }

    #[test]
    fn only_a_clear_answer_means_no_tpm() {
        assert!(usable(0, TPM_VERSION_20));
        assert!(!usable(0, 1), "a TPM 1.2 cannot hold the key");
        assert!(!usable(TBS_E_TPM_NOT_FOUND.0 as u32, 0));
        assert!(!usable(TBS_E_SERVICE_DISABLED.0 as u32, 0));
        assert!(usable(0x8028_400B, 0), "service still starting: try later");
        assert!(usable(0x8028_4001, 0), "internal error: try later");
    }

    fn rand4() -> [u8; 4] {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).unwrap();
        b
    }
}
