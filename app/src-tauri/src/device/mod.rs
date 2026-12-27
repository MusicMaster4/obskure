//! This computer's sealing key for the device slot: the TPM when it works, DPAPI
//! otherwise. Opening or creating a TPM key can take seconds, so the choice is made
//! once, on first use, and a startup thread makes that use early.

mod dpapi;
mod tpm;

pub use dpapi::DpapiDevice;
pub use tpm::TpmDevice;

use obskure_core::{
    DeviceError, DeviceKey, DeviceSecret, Env, LockedVault, Provider, SystemClock,
};
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// How to pick the device key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// The TPM key with this name, or DPAPI when the TPM cannot be used.
    PreferTpm { key_name: String },
    /// The vault on disk was sealed with DPAPI, so DPAPI it stays.
    Dpapi,
}

impl Plan {
    /// Reads the provider from the vault's header, if there is a vault.
    pub fn for_vault(vault: &Path, key_name: &str) -> Plan {
        let tpm = Plan::PreferTpm {
            key_name: key_name.to_owned(),
        };
        // Reading the header needs an Env; this one never seals or unseals anything.
        let env = Env::new(Arc::new(Unusable), Arc::new(SystemClock));
        match LockedVault::open(&env, vault) {
            Ok(locked) if locked.sealed_by() == Provider::Dpapi => Plan::Dpapi,
            _ => tpm,
        }
    }
}

pub struct Device {
    plan: Plan,
    chosen: OnceLock<Box<dyn DeviceKey>>,
    hint: Provider,
}

impl Device {
    pub fn new(plan: Plan) -> Device {
        let hint = match &plan {
            Plan::PreferTpm { .. } if TpmDevice::available() => Provider::Tpm,
            _ => Provider::Dpapi,
        };
        Device {
            plan,
            chosen: OnceLock::new(),
            hint,
        }
    }

    /// Makes the choice now. Blocks while a TPM key is created.
    pub fn warm(&self) {
        self.get();
    }

    pub fn is_ready(&self) -> bool {
        self.chosen.get().is_some()
    }

    /// The provider without waiting: a guess until the choice is made.
    pub fn provider_now(&self) -> Provider {
        self.chosen.get().map_or(self.hint, |d| d.provider())
    }

    fn get(&self) -> &dyn DeviceKey {
        self.chosen.get_or_init(|| choose(&self.plan)).as_ref()
    }
}

fn choose(plan: &Plan) -> Box<dyn DeviceKey> {
    if let Plan::PreferTpm { key_name } = plan {
        if let Ok(tpm) = TpmDevice::open_or_create(key_name) {
            return Box::new(tpm);
        }
    }
    match DpapiDevice::new() {
        Ok(dpapi) => Box::new(dpapi),
        Err(_) => Box::new(Unusable),
    }
}

impl DeviceKey for Device {
    fn id(&self) -> String {
        self.get().id()
    }

    fn provider(&self) -> Provider {
        self.get().provider()
    }

    fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
        self.get().seal(secret)
    }

    fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
        self.get().unseal(sealed)
    }
}

/// No key at all. Matches no slot and seals nothing.
struct Unusable;

impl DeviceKey for Unusable {
    fn id(&self) -> String {
        "unusable".to_owned()
    }

    fn provider(&self) -> Provider {
        Provider::Dpapi
    }

    fn seal(&self, _: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
        Err(DeviceError::Unavailable)
    }

    fn unseal(&self, _: &[u8]) -> Result<DeviceSecret, DeviceError> {
        Err(DeviceError::Unavailable)
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_plan_picks_dpapi() {
        let device = Device::new(Plan::Dpapi);
        assert_eq!(device.provider_now(), Provider::Dpapi);
        assert!(!device.is_ready());
        assert!(device.id().starts_with("dpapi:"));
        assert!(device.is_ready());
        let secret = DeviceSecret::from_slice(&[3u8; 32]).unwrap();
        let sealed = device.seal(&secret).unwrap();
        assert_eq!(device.unseal(&sealed).unwrap().expose(), &[3u8; 32]);
    }

    #[test]
    fn missing_or_damaged_vault_prefers_tpm() {
        let dir = std::env::temp_dir().join(format!("obskure-app-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vault.obsk");
        let tpm = Plan::PreferTpm {
            key_name: "k".into(),
        };
        assert_eq!(Plan::for_vault(&path, "k"), tpm);
        std::fs::write(&path, b"OBSKURE1 not really").unwrap();
        assert_eq!(Plan::for_vault(&path, "k"), tpm);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
