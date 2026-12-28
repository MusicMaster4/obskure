//! Obskure's vault: file format, keys, authenticator, items, generator,
//! strength, address matching, import and update checks.
//!
//! A pure library. It touches no file but the vault (and its backups and
//! temp files), and no OS API except page locking and the [`DeviceKey`] the
//! app provides (TPM, or DPAPI without one). See `docs/ARCHITECTURE.md`.
//!
//! # Lifecycle
//!
//! Every state is a type. A [`LockedVault`] or a [`PendingVault`] has no
//! method that reads an item; only a [`Vault`] does, and the only way to get
//! one is through the authenticator code. Failed steps return [`Rejected`],
//! which hands back the state to retry from when there is one. Secrets come
//! out as [`zeroize::Zeroizing`] strings and nothing secret implements
//! `Debug`, `Clone` or `Serialize`, except values the UI is meant to show.
//!
//! ```
//! use obskure_core::*;
//! use std::sync::{Arc, Mutex};
//!
//! // The app seals with the TPM. This stand-in keeps secrets in its own
//! // memory and hands out a handle, the way a TPM key never leaves the chip.
//! struct Chip {
//!     name: &'static str,
//!     secrets: Mutex<Vec<DeviceSecret>>,
//! }
//!
//! impl DeviceKey for Chip {
//!     fn id(&self) -> String {
//!         self.name.to_owned()
//!     }
//!     fn provider(&self) -> Provider {
//!         Provider::Tpm
//!     }
//!     fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
//!         let mut secrets = self.secrets.lock().unwrap();
//!         secrets.push(DeviceSecret::from_slice(secret.expose())?);
//!         Ok((secrets.len() - 1).to_le_bytes().to_vec())
//!     }
//!     fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
//!         let handle = usize::from_le_bytes(sealed.try_into().map_err(|_| DeviceError::NotHere)?);
//!         let secrets = self.secrets.lock().unwrap();
//!         let secret = secrets.get(handle).ok_or(DeviceError::NotHere)?;
//!         DeviceSecret::from_slice(secret.expose())
//!     }
//! }
//!
//! # fn main() -> Result<(), Error> {
//! # let dir = std::env::temp_dir().join(format!("obskure-core-doc-{}", std::process::id()));
//! # let _ = std::fs::remove_dir_all(&dir);
//! # std::fs::create_dir_all(&dir).unwrap();
//! let path = dir.join("vault.obsk");
//! // The app uses `SystemClock`; a manual clock lets this example skip ahead
//! // to the next authenticator code, since each code works only once.
//! let clock = Arc::new(ManualClock::new(1_798_329_600_000));
//! let chip = Arc::new(Chip { name: "this-pc", secrets: Mutex::new(Vec::new()) });
//! let env = Env::new(chip, clock.clone());
//! let next_code = |phone: &Totp| {
//!     clock.advance(30_000);
//!     phone.code(clock.now_ms())
//! };
//!
//! // Onboarding. `begin` refuses a score below 3 and runs Argon2id.
//! let password = "glacier umbrella turnip cobalt meadow";
//! assert!(strength(password).score >= MASTER_MIN_SCORE);
//! let setup = Setup::begin(&env, password)?;
//! let qr_text = setup.enrollment().uri(); // drawn as a QR code by the app
//! let shown_secret = setup.enrollment().secret(); // "ABCD EFGH ..." behind a toggle
//! let phone = Totp::parse(&qr_text)?; // the user's authenticator app
//! # assert_eq!(shown_secret.split(' ').count(), 8);
//! let confirmed = setup.confirm(&phone.code(clock.now_ms()))?;
//! let recovery = confirmed.recovery_key(); // eight groups, shown once
//! let groups = recovery.groups.as_strs();
//! let written_down = groups.join("-");
//! let answers = [groups[recovery.ask[0]], groups[recovery.ask[1]]];
//! let mut vault = confirmed.finish(answers, &path)?; // file written, vault open
//! assert_eq!(vault.kdf(), KdfParams::DEFAULT);
//!
//! // Items. Every change is saved atomically before the call returns.
//! let github = vault.save_item(ItemInput {
//!     id: None,
//!     kind: ItemKind::Login,
//!     title: "GitHub".into(),
//!     username: "me".into(),
//!     urls: vec!["https://github.com".into()],
//!     favorite: false,
//!     password: Patch::set("hunter2"),
//!     otp: Patch::Keep,
//!     notes: Patch::set("backup codes: ..."),
//! })?;
//! let revealed = vault.reveal(&github.id, RevealField::Password)?; // Zeroizing<String>
//! assert_eq!(revealed.as_str(), "hunter2");
//! assert!(vault.health().weak.contains(&github.id));
//!
//! // The extension asks; the address is checked against the item.
//! assert_eq!(vault.matches("https://github.com/login")?.len(), 1);
//! assert_eq!(vault.fill(&github.id, "https://github.com/login")?.password(), "hunter2");
//! assert_eq!(vault.fill(&github.id, "https://github.com.evil.example/").err(), Some(Error::Mismatch));
//! assert_eq!(vault.fill(&github.id, "http://github.com/").err(), Some(Error::Insecure));
//!
//! // `codeForSecrets`: after `code_required`, `confirm_code`, then retry.
//! vault.set_settings(&SettingsPatch { code_for_secrets: Some(CodePolicy::Always), ..Default::default() })?;
//! assert_eq!(vault.reveal(&github.id, RevealField::Notes).err(), Some(Error::CodeRequired));
//! vault.confirm_code(&next_code(&phone))?;
//! assert_eq!(vault.reveal(&github.id, RevealField::Notes)?.as_str(), "backup codes: ...");
//!
//! // Lock wipes the keys. Unlocking is password, then code.
//! let locked = vault.lock();
//! assert!(!locked.needs_recovery() && env.retry_at().is_none());
//! let pending = locked.unlock(password)?;
//! let mut vault = match pending.verify_code(&next_code(&phone)) {
//!     Ok(vault) => vault,
//!     // `retry` is the pending vault to try again with, or `None` after five
//!     // wrong codes or two minutes: back to the password.
//!     Err(rejected) => return Err(rejected.error),
//! };
//!
//! // Account changes need the password and a code, and rotate every key.
//! let password = "harbor fennel mosaic ember quill";
//! vault.change_master("glacier umbrella turnip cobalt meadow", password, &next_code(&phone))?;
//! let new_key = vault.new_recovery_key(password, &next_code(&phone))?; // old key stops working
//! let written_down_again = new_key.as_strs().join(" ");
//! assert_ne!(written_down, written_down_again);
//! drop(vault.lock());
//!
//! // A new computer: only the recovery key opens the vault, then a new
//! // authenticator is set up and the device slot is rebuilt for this computer.
//! let laptop = Env::new(Arc::new(Chip { name: "laptop", secrets: Mutex::new(Vec::new()) }), clock.clone());
//! let copied = LockedVault::open(&laptop, &path)?;
//! assert!(copied.needs_recovery());
//! assert_eq!(copied.unlock(password).err(), Some(Error::NeedsRecovery));
//! let restore = copied.recover(password, &written_down_again)?;
//! let new_phone = Totp::parse(&restore.enrollment().uri())?;
//! let restored_path = dir.join("restored.obsk");
//! let mut vault = restore.confirm(&next_code(&new_phone), &restored_path)?;
//! assert_eq!(vault.items().len(), 1);
//! vault.delete_item(&github.id)?; // purged for good after 30 days
//! drop(vault);
//! assert!(!LockedVault::open(&laptop, &restored_path)?.needs_recovery());
//!
//! // Updates: `verify_manifest(json, sig, PUBLIC_KEY, Channel::Stable, &current)`
//! // returns the manifest only when its signature holds and it is newer;
//! // then `verify_installer` checks the downloaded file's size and SHA-256.
//! let current: Version = "1.2.0".parse()?;
//! assert!(current < "1.2.1-testing.1".parse()?);
//! # std::fs::remove_dir_all(&dir).unwrap();
//! # Ok(())
//! # }
//! ```

mod base32;
mod clock;
mod crypto;
mod device;
mod email;
mod env;
mod error;
mod format;
mod generator;
mod health;
mod import;
mod items;
mod kdf;
mod keys;
mod memlock;
mod pairing;
mod payload;
mod recent;
mod recovery;
mod sealed;
mod settings;
mod store;
mod strength;
mod throttle;
mod totp;
mod update;
mod urlmatch;
mod vault;

pub use clock::{Clock, ManualClock, SystemClock};
pub use device::{DeviceError, DeviceKey, Provider};
pub use env::Env;
pub use error::{Error, Result};
pub use generator::{generate, generate_for_site, Generated, GeneratorOptions, Mode};
pub use health::Health;
pub use import::Source;
pub use items::{HistoryEntry, ItemInput, ItemKind, ItemSummary, Patch};
pub use kdf::KdfParams;
pub use keys::{DeviceSecret, PairingKey};
pub use pairing::PairingSummary;
pub use recent::GeneratedEntry;
pub use recovery::{RecoveryGroups, RecoveryKey, RecoveryKeyView};
pub use settings::{CodePolicy, Settings, SettingsPatch, VaultSettings};
pub use strength::{strength, Strength, MASTER_MIN_SCORE};
pub use totp::{Algorithm, Enrollment, Otp, Totp};
pub use update::{verify_installer, verify_manifest, Channel, Installer, Manifest, Version};
pub use urlmatch::{match_url, UrlMatch};
pub use vault::{
    CheckAction, CheckResult, CopyField, Emails, Fill, ImportPlan, ImportPreview, LockedVault,
    PendingVault, PhoneInvite, PhoneLink, Rejected, Restore, RevealField, SavedLogin, SearchHit,
    Setup, SetupConfirmed, SiteLogin, Undo, Vault,
};

#[cfg(any(test, feature = "test-support"))]
pub use device::MemoryDevice;

pub use zeroize;
