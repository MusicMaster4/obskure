//! This computer's sealing key for the device slot. A computer with a TPM 2.0 uses the
//! TPM and nothing else: a TPM that fails is tried again later, never replaced by DPAPI.
//! DPAPI seals only where there is no TPM to use, and opens a vault this computer already
//! sealed with it. Opening or creating a TPM key can take seconds, so a startup thread
//! does it early.

mod dpapi;
mod tpm;

pub use dpapi::DpapiDevice;
pub use tpm::TpmDevice;

use obskure_core::{DeviceError, DeviceKey, DeviceSecret, Env, LockedVault, Provider, SystemClock};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How to pick the device key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// The TPM key with this name, or DPAPI when the computer has no TPM 2.0.
    PreferTpm { key_name: String },
    /// The vault on disk was sealed with DPAPI by this user on this computer.
    Dpapi,
}

impl Plan {
    /// Reads the provider from the vault's header, if there is a vault. A DPAPI vault
    /// from elsewhere needs the recovery key anyway, and is then sealed the normal way.
    pub fn for_vault(vault: &Path, key_name: &str) -> Plan {
        let tpm = Plan::PreferTpm {
            key_name: key_name.to_owned(),
        };
        let Ok(dpapi) = DpapiDevice::new() else {
            return tpm;
        };
        // Reading the header and comparing ids never seals or unseals anything.
        let env = Env::new(Arc::new(dpapi), Arc::new(SystemClock));
        match LockedVault::open(&env, vault) {
            Ok(locked) if locked.sealed_by() == Provider::Dpapi && !locked.needs_recovery() => {
                Plan::Dpapi
            }
            _ => tpm,
        }
    }
}

/// How hard to try a key that does not open.
#[derive(Debug, Clone, Copy)]
struct Pace {
    /// Attempts in a row, `gap` apart.
    tries: u32,
    gap: Duration,
    /// After a failed round, no new round for this long, doubling up to `max_wait`.
    first_wait: Duration,
    max_wait: Duration,
    /// How long `warm` keeps trying.
    warm_for: Duration,
}

const PACE: Pace = Pace {
    tries: 3,
    gap: Duration::from_millis(500),
    first_wait: Duration::from_secs(1),
    max_wait: Duration::from_secs(30),
    warm_for: Duration::from_secs(120),
};

#[derive(Default)]
struct Retry {
    failed_rounds: u32,
    next: Option<Instant>,
}

type Opener = Box<dyn Fn() -> Option<Box<dyn DeviceKey>> + Send + Sync>;

pub struct Device {
    provider: Provider,
    open: Opener,
    key: OnceLock<Box<dyn DeviceKey>>,
    /// Held during a round, so callers wait for it instead of starting their own.
    retry: Mutex<Retry>,
    pace: Pace,
}

impl Device {
    pub fn new(plan: Plan) -> Device {
        match plan {
            Plan::PreferTpm { key_name } if tpm::present() => Device::with(
                Provider::Tpm,
                Box::new(move || {
                    let key = TpmDevice::open_or_create(&key_name).ok()?;
                    Some(Box::new(key) as Box<dyn DeviceKey>)
                }),
                PACE,
            ),
            _ => Device::with(
                Provider::Dpapi,
                Box::new(|| Some(Box::new(DpapiDevice::new().ok()?) as Box<dyn DeviceKey>)),
                PACE,
            ),
        }
    }

    fn with(provider: Provider, open: Opener, pace: Pace) -> Device {
        Device {
            provider,
            open,
            key: OnceLock::new(),
            retry: Mutex::default(),
            pace,
        }
    }

    /// Opens the key now, trying for a while. Blocks. True if it opened only after a
    /// failed round, when what was shown in the meantime may need refreshing.
    pub fn warm(&self) -> bool {
        let deadline = Instant::now() + self.pace.warm_for;
        let mut late = false;
        while self.key().is_none() {
            late = true;
            let next = self.retry.lock().unwrap_or_else(|p| p.into_inner()).next;
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            sleep(
                next.map_or(self.pace.gap, |t| t.saturating_duration_since(now))
                    .max(self.pace.gap),
            );
        }
        late
    }

    pub fn is_ready(&self) -> bool {
        self.key.get().is_some()
    }

    /// What seals the device secret on this computer. Known from the start.
    pub fn provider_now(&self) -> Provider {
        self.provider
    }

    /// The key, opened on first use. None while it fails, until the next round is due.
    fn key(&self) -> Option<&dyn DeviceKey> {
        if let Some(key) = self.key.get() {
            return Some(key.as_ref());
        }
        let mut retry = self.retry.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(key) = self.key.get() {
            return Some(key.as_ref());
        }
        if retry.next.is_some_and(|next| Instant::now() < next) {
            return None;
        }
        for attempt in 0..self.pace.tries {
            if attempt > 0 {
                sleep(self.pace.gap);
            }
            if let Some(key) = (self.open)() {
                return Some(self.key.get_or_init(|| key).as_ref());
            }
        }
        retry.failed_rounds += 1;
        let doubled = self
            .pace
            .first_wait
            .saturating_mul(1 << (retry.failed_rounds - 1).min(16));
        retry.next = Some(Instant::now() + doubled.min(self.pace.max_wait));
        None
    }
}

impl DeviceKey for Device {
    /// Empty while the key does not open: the core then refuses to seal a new header,
    /// and nothing else can take the key's place.
    fn id(&self) -> String {
        self.key().map(|key| key.id()).unwrap_or_default()
    }

    fn provider(&self) -> Provider {
        self.provider
    }

    fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
        self.key().ok_or(DeviceError::Unavailable)?.seal(secret)
    }

    fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
        self.key().ok_or(DeviceError::Unavailable)?.unseal(sealed)
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A key that seals by copying: enough to see which key did the work.
    struct Plain(&'static str);

    impl DeviceKey for Plain {
        fn id(&self) -> String {
            self.0.to_owned()
        }

        fn provider(&self) -> Provider {
            Provider::Tpm
        }

        fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
            Ok(secret.expose().to_vec())
        }

        fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
            DeviceSecret::from_slice(sealed)
        }
    }

    const QUICK: Pace = Pace {
        tries: 2,
        gap: Duration::from_millis(1),
        first_wait: Duration::from_millis(60),
        max_wait: Duration::from_millis(100),
        warm_for: Duration::from_secs(5),
    };

    /// A key that fails to open `failures` times, then opens. Counts the attempts.
    fn flaky(failures: u32, calls: Arc<AtomicU32>) -> Device {
        Device::with(
            Provider::Tpm,
            Box::new(move || {
                let n = calls.fetch_add(1, Ordering::SeqCst);
                (n >= failures).then(|| Box::new(Plain("tpm:flaky")) as Box<dyn DeviceKey>)
            }),
            QUICK,
        )
    }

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
    fn a_tpm_computer_plans_the_tpm() {
        let device = Device::new(Plan::PreferTpm {
            key_name: "unused".into(),
        });
        let expected = if tpm::present() {
            Provider::Tpm
        } else {
            Provider::Dpapi
        };
        assert_eq!(
            device.provider_now(),
            expected,
            "decided before any key opens"
        );
        assert!(!device.is_ready());
    }

    #[test]
    fn a_failing_tpm_is_never_replaced() {
        let calls = Arc::new(AtomicU32::new(0));
        let device = flaky(u32::MAX, calls.clone());
        let secret = DeviceSecret::from_slice(&[9u8; 32]).unwrap();
        assert_eq!(device.id(), "", "no id, so the core seals no header");
        assert_eq!(device.seal(&secret).err(), Some(DeviceError::Unavailable));
        assert_eq!(
            device.unseal(&[0u8; 256]).err(),
            Some(DeviceError::Unavailable)
        );
        assert_eq!(device.provider(), Provider::Tpm);
        assert_eq!(device.provider_now(), Provider::Tpm);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "one round of two tries, then a pause"
        );
        assert!(!device.is_ready());
    }

    #[test]
    fn a_tpm_that_comes_back_is_used() {
        let calls = Arc::new(AtomicU32::new(0));
        let device = flaky(3, calls.clone());
        assert_eq!(device.id(), "");
        assert_eq!(device.id(), "", "within the pause: no new attempt");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        sleep(QUICK.first_wait + Duration::from_millis(20));
        assert_eq!(device.id(), "tpm:flaky", "the next round opens it");
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        let secret = DeviceSecret::from_slice(&[4u8; 32]).unwrap();
        let sealed = device.seal(&secret).unwrap();
        assert_eq!(device.unseal(&sealed).unwrap().expose(), &[4u8; 32]);
        assert_eq!(calls.load(Ordering::SeqCst), 4, "opened once, kept");
    }

    #[test]
    fn warm_keeps_trying_and_says_it_was_late() {
        let calls = Arc::new(AtomicU32::new(0));
        let device = flaky(5, calls.clone());
        assert!(device.warm(), "opened after failed rounds");
        assert!(device.is_ready());
        let on_time = flaky(0, Arc::new(AtomicU32::new(0)));
        assert!(!on_time.warm());
    }

    #[test]
    fn warm_gives_up_in_time() {
        let pace = Pace {
            warm_for: Duration::from_millis(200),
            ..QUICK
        };
        let device = Device::with(Provider::Tpm, Box::new(|| None), pace);
        let start = Instant::now();
        assert!(!device.warm());
        assert!(start.elapsed() < Duration::from_secs(2));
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

/// Needs the core's test KDF and memory device.
#[cfg(all(test, feature = "test-support"))]
mod plan_tests {
    use super::*;
    use obskure_core::{ManualClock, MemoryDevice, Setup, Totp};

    const PW: &str = "tundra ember pilot lucid violet";
    const T0: u64 = 1_800_000_000_000;

    fn vault_sealed_by(device: Arc<dyn DeviceKey>, path: &Path) {
        let clock = Arc::new(ManualClock::new(T0));
        let env = Env::new(device, clock);
        let setup = Setup::begin_with_test_kdf(&env, PW).unwrap();
        let phone = Totp::parse(&setup.enrollment().uri()).unwrap();
        let confirmed = setup.confirm(&phone.code(T0)).unwrap();
        let view = confirmed.recovery_key();
        let groups = view.groups.as_strs();
        let answers = [groups[view.ask[0]], groups[view.ask[1]]];
        confirmed.finish(answers, path).unwrap();
    }

    #[test]
    fn only_a_dpapi_vault_of_this_computer_stays_on_dpapi() {
        let dir = std::env::temp_dir().join(format!("obskure-plan-dpapi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tpm = Plan::PreferTpm {
            key_name: "k".into(),
        };

        let here = dir.join("here.obsk");
        vault_sealed_by(Arc::new(DpapiDevice::new().unwrap()), &here);
        assert_eq!(Plan::for_vault(&here, "k"), Plan::Dpapi);

        let elsewhere = dir.join("elsewhere.obsk");
        let other =
            MemoryDevice::with_provider("dpapi:0123456789abcdef0123456789abcdef", Provider::Dpapi);
        vault_sealed_by(Arc::new(other), &elsewhere);
        assert_eq!(
            Plan::for_vault(&elsewhere, "k"),
            tpm,
            "recovered, then sealed the normal way"
        );

        let tpm_vault = dir.join("tpm.obsk");
        vault_sealed_by(Arc::new(MemoryDevice::new("tpm:0123")), &tpm_vault);
        assert_eq!(Plan::for_vault(&tpm_vault, "k"), tpm);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
