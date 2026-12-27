//! End-to-end tests of the vault states, with tiny Argon2 parameters.

use super::*;
use crate::clock::{Clock, ManualClock, DAY, MINUTE};
use crate::device::{DeviceError, DeviceKey, MemoryDevice, Provider};
use crate::format::{Kdf, PREFIX};
use crate::items::{ItemInput, ItemKind, Patch};
use crate::kdf::{KdfParams, TEST_PARAMS};
use crate::keys::{DeviceSecret, PairingKey};
use crate::settings::{CodePolicy, SettingsPatch};
use crate::store::tests::TempDir;
use crate::totp::Totp;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) const T0: u64 = 1_798_329_600_000;
pub(super) const PW: &str = "glacier umbrella turnip cobalt meadow";
pub(super) const PW2: &str = "harbor fennel mosaic ember quill";

pub(super) struct Fixture {
    pub(super) dir: TempDir,
    pub(super) clock: Arc<ManualClock>,
    device: Arc<MemoryDevice>,
    pub(super) env: Env,
    pub(super) phone: Totp,
    pub(super) recovery: String,
    pub(super) path: PathBuf,
}

impl Fixture {
    pub(super) fn new() -> (Fixture, Vault) {
        let dir = TempDir::new();
        let clock = Arc::new(ManualClock::new(T0));
        let device = Arc::new(MemoryDevice::new("this-pc"));
        let env = Env::new(device.clone(), clock.clone());
        let setup = Setup::begin_with_test_kdf(&env, PW).unwrap();
        let phone = Totp::parse(&setup.enrollment().uri()).unwrap();
        let confirmed = setup.confirm(&phone.code(T0)).unwrap();
        let view = confirmed.recovery_key();
        let groups = view.groups.as_strs();
        let recovery = groups.join("-");
        let answers = [groups[view.ask[0]], groups[view.ask[1]]];
        let path = dir.join("vault.obsk");
        let vault = confirmed.finish(answers, &path).unwrap();
        (
            Fixture {
                dir,
                clock,
                device,
                env,
                phone,
                recovery,
                path,
            },
            vault,
        )
    }

    pub(super) fn next_code(&self) -> String {
        self.clock.advance(30_000);
        self.phone.code(self.clock.now_ms())
    }

    pub(super) fn locked(&self) -> LockedVault {
        LockedVault::open(&self.env, &self.path).unwrap()
    }

    pub(super) fn unlock(&self) -> Vault {
        self.unlock_with(PW)
    }

    pub(super) fn unlock_with(&self, password: &str) -> Vault {
        self.locked()
            .unlock(password)
            .unwrap()
            .verify_code(&self.next_code())
            .unwrap()
    }

    /// Same computer, fresh wrong-password counter.
    pub(super) fn fresh_env(&self) -> Env {
        Env::new(self.device.clone(), self.clock.clone())
    }

    pub(super) fn other_computer(&self) -> Env {
        Env::new(Arc::new(MemoryDevice::new("laptop")), self.clock.clone())
    }

    pub(super) fn file(&self) -> Vec<u8> {
        std::fs::read(&self.path).unwrap()
    }

    pub(super) fn backups(&self) -> usize {
        std::fs::read_dir(self.dir.join("backups"))
            .map(|d| d.count())
            .unwrap_or(0)
    }
}

pub(super) fn login(title: &str, url: &str, username: &str, password: &str) -> ItemInput {
    ItemInput {
        id: None,
        kind: ItemKind::Login,
        title: title.into(),
        username: username.into(),
        urls: vec![url.into()],
        favorite: false,
        password: Patch::set(password),
        otp: Patch::Keep,
        notes: Patch::Keep,
    }
}

/// Tries every way into a file held in memory, with a fresh throttle.
fn try_open(f: &Fixture, bytes: &[u8]) -> Result<()> {
    let file = format::parse(bytes)?;
    let locked = LockedVault::from_parts(f.fresh_env(), f.path.clone(), file);
    let code = f.phone.code(f.clock.now_ms() + 30_000);
    locked.unlock(PW)?.verify_code(&code)?;
    Ok(())
}

#[test]
fn setup_unlock_round_trip() {
    let (f, mut vault) = Fixture::new();
    assert!(f.path.exists());
    assert_eq!(vault.kdf(), TEST_PARAMS);
    assert_eq!(vault.sealed_by(), Provider::Tpm);
    let item = vault
        .save_item(login(
            "GitHub",
            "https://github.com",
            "me",
            "s3cret-Pa55word!",
        ))
        .unwrap();
    drop(vault.lock());
    let bytes = f.file();
    assert!(
        !bytes.windows(16).any(|w| w == b"s3cret-Pa55word!"),
        "password in clear on disk"
    );
    assert!(
        !bytes.windows(6).any(|w| w == b"GitHub"),
        "title in clear on disk"
    );
    let header_len = u32::from_le_bytes(bytes[8..PREFIX].try_into().unwrap()) as usize;
    assert!(
        (bytes.len() - PREFIX - header_len - 16).is_multiple_of(4096),
        "payload not padded"
    );

    let locked = f.locked();
    assert!(!locked.needs_recovery());
    assert_eq!(locked.kdf(), TEST_PARAMS);
    let mut vault = locked
        .unlock(PW)
        .unwrap()
        .verify_code(&f.next_code())
        .unwrap();
    let items = vault.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0], item);
    assert_eq!(
        vault
            .reveal(&item.id, RevealField::Password)
            .unwrap()
            .as_str(),
        "s3cret-Pa55word!"
    );
}

#[test]
fn setup_refuses_weak_passwords_codes_answers_and_overwrites() {
    let dir = TempDir::new();
    let clock = Arc::new(ManualClock::new(T0));
    let env = Env::new(Arc::new(MemoryDevice::new("pc")), clock.clone());
    assert_eq!(
        Setup::begin_with_test_kdf(&env, "password1").err(),
        Some(Error::WeakPassword)
    );
    let setup = Setup::begin_with_test_kdf(&env, PW).unwrap();
    let phone = Totp::parse(&setup.enrollment().uri()).unwrap();
    let rejected = setup.confirm("000000").unwrap_err();
    assert_eq!(rejected.error, Error::WrongCode { left: None });
    let confirmed = rejected.retry.unwrap().confirm(&phone.code(T0)).unwrap();
    let view = confirmed.recovery_key();
    let groups: Vec<String> = view
        .groups
        .as_strs()
        .iter()
        .map(|s| s.to_string())
        .collect();
    let [a, b] = view.ask;
    let wrong = [a, b].map(|i| groups[(i + 1) % 8].as_str());
    let rejected = confirmed.finish(wrong, dir.join("v.obsk")).unwrap_err();
    assert_eq!(rejected.error, Error::WrongAnswer);
    let confirmed = rejected.retry.unwrap();
    std::fs::write(dir.join("taken.obsk"), b"someone else's vault").unwrap();
    let lower = [groups[a].to_lowercase(), groups[b].to_lowercase()];
    let rejected = confirmed
        .finish([&lower[0], &lower[1]], dir.join("taken.obsk"))
        .unwrap_err();
    assert_eq!(rejected.error, Error::Invalid("vault exists"));
    assert_eq!(
        std::fs::read(dir.join("taken.obsk")).unwrap(),
        b"someone else's vault"
    );
    rejected
        .retry
        .unwrap()
        .finish([&lower[0], &lower[1]], dir.join("v.obsk"))
        .unwrap();
}

#[test]
fn wrong_password_is_throttled() {
    let (f, vault) = Fixture::new();
    let locked = vault.lock();
    for _ in 0..5 {
        assert_eq!(locked.unlock("wrong").err(), Some(Error::WrongPassword));
    }
    assert_eq!(f.env.retry_at(), None);
    assert_eq!(locked.unlock("wrong").err(), Some(Error::WrongPassword));
    let retry_at = f.clock.now_ms() + 5_000;
    assert_eq!(f.env.retry_at(), Some(retry_at));
    // Even the right password waits.
    assert_eq!(locked.unlock(PW).err(), Some(Error::Throttled { retry_at }));
    f.clock.set(retry_at);
    assert_eq!(locked.unlock("wrong").err(), Some(Error::WrongPassword));
    assert_eq!(f.env.retry_at(), Some(retry_at + 15_000));
    f.clock.advance(15_000);
    assert!(locked.unlock(PW).is_ok());
    assert_eq!(f.env.retry_at(), None);
    // The counter outlives the locked vault: it lives in the Env.
    for _ in 0..6 {
        let _ = f.locked().unlock("wrong");
    }
    assert!(f.env.retry_at().is_some());
}

#[test]
fn wrong_device_needs_recovery_and_is_not_counted() {
    let (f, vault) = Fixture::new();
    drop(vault);
    let laptop = f.other_computer();
    let locked = LockedVault::open(&laptop, &f.path).unwrap();
    assert!(locked.needs_recovery());
    for _ in 0..10 {
        assert_eq!(locked.unlock(PW).err(), Some(Error::NeedsRecovery));
    }
    assert_eq!(laptop.retry_at(), None);
    // Same name, different key: the TPM was cleared or the disk moved.
    let impostor = Env::new(Arc::new(MemoryDevice::new("this-pc")), f.clock.clone());
    let locked = LockedVault::open(&impostor, &f.path).unwrap();
    assert!(!locked.needs_recovery());
    assert_eq!(locked.unlock(PW).err(), Some(Error::NeedsRecovery));
}

struct Broken;

impl DeviceKey for Broken {
    fn id(&self) -> String {
        "this-pc".into()
    }
    fn provider(&self) -> Provider {
        Provider::Dpapi
    }
    fn seal(&self, _secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
        Err(DeviceError::Unavailable)
    }
    fn unseal(&self, _sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
        Err(DeviceError::Unavailable)
    }
}

#[test]
fn unavailable_device_is_an_io_error() {
    let (f, vault) = Fixture::new();
    drop(vault);
    let env = Env::new(Arc::new(Broken), f.clock.clone());
    assert_eq!(
        LockedVault::open(&env, &f.path).unwrap().unlock(PW).err(),
        Some(Error::Device)
    );
    assert_eq!(env.retry_at(), None);
    let setup = Setup::begin_with_test_kdf(&env, PW).unwrap();
    let phone = Totp::parse(&setup.enrollment().uri()).unwrap();
    let confirmed = setup.confirm(&phone.code(T0)).unwrap();
    let view = confirmed.recovery_key();
    let g = view.groups.as_strs();
    let rejected = confirmed
        .finish([g[view.ask[0]], g[view.ask[1]]], f.dir.join("new.obsk"))
        .unwrap_err();
    assert_eq!(rejected.error, Error::Device);
    assert!(!f.dir.join("new.obsk").exists());
}

#[test]
fn wrong_recovery_key() {
    let (f, vault) = Fixture::new();
    drop(vault);
    let laptop = f.other_computer();
    let locked = LockedVault::open(&laptop, &f.path).unwrap();
    let other_key = RecoveryKey::generate().unwrap().groups().as_strs().join("");
    assert_eq!(
        locked.recover(PW, &other_key).err(),
        Some(Error::WrongRecoveryKey)
    );
    assert_eq!(
        locked.recover(PW2, &f.recovery).err(),
        Some(Error::WrongRecoveryKey)
    );
    // Malformed keys are refused before any work and are not counted.
    for _ in 0..10 {
        assert_eq!(
            locked.recover(PW, "not a key").err(),
            Some(Error::WrongRecoveryKey)
        );
    }
    assert_eq!(laptop.retry_at(), None);
    for _ in 0..4 {
        let _ = locked.recover(PW, &other_key);
    }
    assert!(
        laptop.retry_at().is_some(),
        "wrong keys share the password throttle"
    );
    f.clock.advance(MINUTE);
    let forgiving = f
        .recovery
        .to_lowercase()
        .replace('-', " ")
        .replace('0', "o");
    assert!(locked.recover(PW, &forgiving).is_ok());
}

#[test]
fn code_step_rules() {
    let (f, vault) = Fixture::new();
    drop(vault);
    let locked = f.locked();

    // Five wrong codes go back to the password.
    let mut pending = locked.unlock(PW).unwrap();
    for left in (1..5u8).rev() {
        let r = pending.verify_code("000000").unwrap_err();
        assert_eq!(r.error, Error::WrongCode { left: Some(left) });
        pending = *r.retry.unwrap();
    }
    let r = pending.verify_code("000000").unwrap_err();
    assert_eq!(r.error, Error::WrongCode { left: Some(0) });
    assert!(r.retry.is_none());

    // Two minutes and the step expires.
    let pending = locked.unlock(PW).unwrap();
    assert_eq!(pending.expires_at(), f.clock.now_ms() + 2 * MINUTE);
    f.clock.advance(2 * MINUTE + 1);
    let r = pending
        .verify_code(&f.phone.code(f.clock.now_ms()))
        .unwrap_err();
    assert_eq!((r.error, r.retry.is_none()), (Error::Expired, true));

    // A code works once, and that survives locking: the step is saved.
    let code = f.next_code();
    let vault = locked.unlock(PW).unwrap().verify_code(&code).unwrap();
    drop(vault.lock());
    let r = f
        .locked()
        .unlock(PW)
        .unwrap()
        .verify_code(&code)
        .unwrap_err();
    assert_eq!(r.error, Error::WrongCode { left: Some(4) });
    // An older code than the last one used is refused too.
    let earlier = f.phone.code(f.clock.now_ms() - 30_000);
    let r = r.retry.unwrap().verify_code(&earlier).unwrap_err();
    assert_eq!(r.error, Error::WrongCode { left: Some(3) });
    assert!(r.retry.unwrap().verify_code(&f.next_code()).is_ok());
}

/// Flips one bit in every byte of the file. Each change must be refused.
#[test]
fn every_tampered_byte_is_rejected() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    drop(vault.lock());
    let good = f.file();
    try_open(&f, &good).unwrap();
    let header_len = u32::from_le_bytes(good[8..12].try_into().unwrap()) as usize;
    let regions = [
        (0, 8, "magic"),
        (8, 12, "length"),
        (12, PREFIX + header_len, "header"),
        (PREFIX + header_len, good.len(), "payload"),
    ];
    for (start, end, name) in regions {
        for i in start..end {
            for bit in [0x01u8, 0x80] {
                let mut bad = good.clone();
                bad[i] ^= bit;
                assert!(
                    try_open(&f, &bad).is_err(),
                    "{name} byte {i} bit {bit:#x} accepted"
                );
            }
        }
    }
}

#[test]
fn truncated_and_extended_files_are_rejected() {
    let (f, vault) = Fixture::new();
    drop(vault);
    let good = f.file();
    for len in 0..good.len() {
        assert!(try_open(&f, &good[..len]).is_err(), "truncated to {len}");
    }
    for extra in [1usize, 15, 16, 4096, 4096 + 16] {
        let mut longer = good.clone();
        longer.extend(std::iter::repeat_n(0u8, extra));
        assert!(try_open(&f, &longer).is_err(), "extended by {extra}");
    }
    let oversized = f.dir.join("big.obsk");
    std::fs::File::create(&oversized)
        .unwrap()
        .set_len(format::MAX_FILE as u64 + 1)
        .unwrap();
    assert_eq!(
        LockedVault::open(&f.env, &oversized).err(),
        Some(Error::Corrupt)
    );
    assert_eq!(
        LockedVault::open(&f.env, f.dir.join("missing.obsk")).err(),
        Some(Error::Io(std::io::ErrorKind::NotFound))
    );
}

fn with_kdf(bytes: &[u8], change: impl FnOnce(&mut Kdf)) -> Vec<u8> {
    let file = format::parse(bytes).unwrap();
    let mut header = file.header.clone();
    change(&mut header.kdf);
    format::build(&serde_json::to_vec(&header).unwrap(), &file.ciphertext).unwrap()
}

#[test]
fn downgraded_kdf_parameters_are_rejected() {
    let (f, vault) = Fixture::new();
    drop(vault);
    let good = f.file();
    let weak = [
        KdfParams {
            m_kib: 32 * 1024,
            t: 3,
            p: 4,
        },
        KdfParams {
            m_kib: 256 * 1024,
            t: 1,
            p: 4,
        },
        KdfParams {
            m_kib: 64,
            t: 2,
            p: 1,
        },
        KdfParams {
            m_kib: 64 * 1024 - 1,
            t: 2,
            p: 1,
        },
        KdfParams {
            m_kib: 256 * 1024,
            t: 3,
            p: 0,
        },
        KdfParams {
            m_kib: 2 * 1024 * 1024,
            t: 3,
            p: 4,
        },
        KdfParams {
            m_kib: 256 * 1024,
            t: 17,
            p: 4,
        },
    ];
    for p in weak {
        let bad = with_kdf(&good, |k| {
            k.m = p.m_kib;
            k.t = p.t;
            k.p = p.p;
        });
        assert_eq!(
            format::parse(&bad).err(),
            Some(Error::Corrupt),
            "{p:?} accepted"
        );
    }
    let other_alg = with_kdf(&good, |k| k.alg = "argon2d".into());
    assert_eq!(format::parse(&other_alg).err(), Some(Error::Corrupt));
    // Parameters within bounds but not the ones sealed: the header is the
    // payload's associated data, so nothing opens.
    let swapped = with_kdf(&good, |k| {
        k.m = KdfParams::MIN.m_kib;
        k.t = KdfParams::MIN.t;
        k.p = KdfParams::MIN.p;
    });
    assert!(try_open(&f, &swapped).is_err());
}

#[test]
fn crash_between_temp_and_replace_keeps_the_vault() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("Before", "https://a.com", "me", "pw1"))
        .unwrap();
    let before = f.file();
    let staged = crate::store::stage(&f.path, b"half-written next version").unwrap();
    let temp = staged.path().to_path_buf();
    std::mem::forget(staged);
    assert_eq!(f.file(), before);
    {
        let locked = LockedVault::open(&f.fresh_env(), &f.path).unwrap();
        let code = f.next_code();
        let other = locked.unlock(PW).unwrap().verify_code(&code).unwrap();
        assert_eq!(other.items()[0].title, "Before");
        assert!(
            !temp.exists(),
            "the save after opening removed the stale temp file"
        );
    }
    vault
        .save_item(login("After", "https://b.com", "me", "pw2"))
        .unwrap();
    assert_eq!(f.unlock().items().len(), 2);
}

#[test]
fn failed_save_rolls_back_memory() {
    let (f, mut vault) = Fixture::new();
    let kept = vault
        .save_item(login("Kept", "https://a.com", "me", "pw1"))
        .unwrap();
    // A directory where the temp file would go makes the next save fail.
    vault.core.path = f.dir.join("missing-dir").join("blocked").join("vault.obsk");
    std::fs::create_dir_all(f.dir.join("missing-dir")).unwrap();
    std::fs::write(
        f.dir.join("missing-dir").join("blocked"),
        b"a file, not a folder",
    )
    .unwrap();
    assert!(vault
        .save_item(login("Lost", "https://b.com", "me", "pw2"))
        .is_err());
    assert!(vault.delete_item(&kept.id).is_err());
    assert_eq!(vault.items(), vec![kept]);
}

/// Random mutations of a real file: the parser must never panic, and nothing
/// but the original may open.
#[test]
fn parser_fuzz() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    drop(vault.lock());
    let good = f.file();
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut rand = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let started = std::time::Instant::now();
    let mut opened = 0;
    for round in 0..6000u32 {
        let mut bytes = good.clone();
        let edits = 1 + rand() % 4;
        for _ in 0..edits {
            let at = (rand() as usize) % bytes.len().max(1);
            match rand() % 6 {
                0 => bytes[at] = rand() as u8,
                1 => bytes.insert(at, rand() as u8),
                2 if !bytes.is_empty() => {
                    bytes.remove(at);
                }
                3 => bytes.truncate(at),
                4 => {
                    let len = (rand() % 64) as usize;
                    let start = at.min(bytes.len());
                    bytes.splice(start..start, (0..len).map(|_| rand() as u8));
                }
                _ => {
                    if bytes.len() >= 12 {
                        let len = (rand() as u32) % 70_000;
                        bytes[8..12].copy_from_slice(&len.to_le_bytes());
                    }
                }
            }
        }
        if bytes == good {
            continue;
        }
        if try_open(&f, &bytes).is_ok() {
            opened += 1;
        }
        if round % 1000 == 0 {
            assert!(started.elapsed().as_secs() < 120, "fuzz loop too slow");
        }
    }
    assert_eq!(opened, 0);
    // Random bytes behind a valid prefix.
    for len in [0usize, 1, 100, 5000] {
        let mut bytes = b"OBSKURE1".to_vec();
        bytes.extend((len as u32).to_le_bytes());
        bytes.extend((0..len + 4112).map(|_| rand() as u8));
        assert!(format::parse(&bytes).is_err());
    }
}

#[test]
fn change_master_rotates_everything() {
    let (f, mut vault) = Fixture::new();
    let item = vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    vault
        .save_item(login("B", "https://b.com", "me", "pw"))
        .unwrap();
    assert!(f.backups() > 0);
    let before = format::parse(&f.file()).unwrap().header;

    assert_eq!(
        vault.change_master(PW, "password1", &f.next_code()).err(),
        Some(Error::WeakPassword)
    );
    assert_eq!(
        vault.change_master("wrong", PW2, &f.next_code()).err(),
        Some(Error::WrongPassword)
    );
    assert_eq!(
        vault.change_master(PW, PW2, "000000").err(),
        Some(Error::WrongCode { left: Some(4) })
    );
    vault.change_master(PW, PW2, &f.next_code()).unwrap();
    assert_eq!(f.backups(), 0, "backups under the old password are gone");

    let after = format::parse(&f.file()).unwrap().header;
    assert_eq!(after.vault_id.0, before.vault_id.0);
    assert_ne!(after.kdf.salt.0, before.kdf.salt.0);
    assert_ne!(after.device_slot().sealed, before.device_slot().sealed);
    assert_ne!(after.device_slot().wrapped, before.device_slot().wrapped);
    assert_ne!(
        after.recovery_slot().wrapped,
        before.recovery_slot().wrapped
    );
    assert_eq!(
        vault
            .reveal(&item.id, RevealField::Password)
            .unwrap()
            .as_str(),
        "pw"
    );
    drop(vault);

    assert_eq!(f.locked().unlock(PW).err(), Some(Error::WrongPassword));
    let vault = f.unlock_with(PW2);
    assert_eq!(vault.items().len(), 2);
    drop(vault);
    // The recovery key is the same and still works with the new password.
    let laptop = f.other_computer();
    assert!(LockedVault::open(&laptop, &f.path)
        .unwrap()
        .recover(PW2, &f.recovery)
        .is_ok());
    assert_eq!(
        LockedVault::open(&laptop, &f.path)
            .unwrap()
            .recover(PW, &f.recovery)
            .err(),
        Some(Error::WrongRecoveryKey)
    );
}

#[test]
fn new_recovery_key_retires_the_old_one() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    let old_file = f.file();
    let groups = vault.new_recovery_key(PW, &f.next_code()).unwrap();
    let new_key = groups.as_strs().join("");
    assert_ne!(new_key, f.recovery.replace('-', ""));
    assert_eq!(f.backups(), 0);
    drop(vault);
    let laptop = f.other_computer();
    let locked = LockedVault::open(&laptop, &f.path).unwrap();
    assert_eq!(
        locked.recover(PW, &f.recovery).err(),
        Some(Error::WrongRecoveryKey)
    );
    assert!(locked.recover(PW, &new_key).is_ok());
    // The file from before the change still has the old slots: that is why
    // backups are deleted. It must not open with the new key.
    let old = format::parse(&old_file).unwrap();
    let old_locked = LockedVault::from_parts(f.other_computer(), f.path.clone(), old);
    assert_eq!(
        old_locked.recover(PW, &new_key).err(),
        Some(Error::WrongRecoveryKey)
    );
    assert!(f.unlock().count() == 1);
}

#[test]
fn restore_on_another_computer() {
    let (f, mut vault) = Fixture::new();
    let item = vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    drop(vault);
    let before = format::parse(&f.file()).unwrap().header;
    let laptop_device = Arc::new(MemoryDevice::with_provider("laptop", Provider::Dpapi));
    let laptop = Env::new(laptop_device, f.clock.clone());
    let restore = LockedVault::open(&laptop, &f.path)
        .unwrap()
        .recover(PW, &f.recovery)
        .unwrap();
    let new_phone = Totp::parse(&restore.enrollment().uri()).unwrap();
    let r = restore
        .confirm(&f.next_code(), f.dir.join("laptop.obsk"))
        .unwrap_err();
    assert_eq!(
        r.error,
        Error::WrongCode { left: None },
        "the old authenticator is not enough"
    );
    f.clock.advance(30_000);
    let dest = f.dir.join("laptop.obsk");
    let mut vault = r
        .retry
        .unwrap()
        .confirm(&new_phone.code(f.clock.now_ms()), &dest)
        .unwrap();
    assert_eq!(vault.path(), dest.as_path());
    assert_eq!(vault.sealed_by(), Provider::Dpapi);
    assert_eq!(
        vault
            .reveal(&item.id, RevealField::Password)
            .unwrap()
            .as_str(),
        "pw"
    );
    drop(vault);

    let after = format::parse(&std::fs::read(&dest).unwrap())
        .unwrap()
        .header;
    assert_eq!(after.vault_id.0, before.vault_id.0);
    assert_eq!(
        after.kdf.salt.0, before.kdf.salt.0,
        "the password did not change"
    );
    assert_ne!(after.nonce.0, before.nonce.0);
    assert_eq!(after.device_slot().id, "laptop");
    // The laptop opens it with password and the new phone; this computer no longer can.
    let locked = LockedVault::open(&laptop, &dest).unwrap();
    assert!(!locked.needs_recovery());
    f.clock.advance(30_000);
    let pending = locked.unlock(PW).unwrap();
    let r = pending
        .verify_code(&f.phone.code(f.clock.now_ms()))
        .unwrap_err();
    assert!(matches!(r.error, Error::WrongCode { .. }));
    assert!(r
        .retry
        .unwrap()
        .verify_code(&new_phone.code(f.clock.now_ms()))
        .is_ok());
    assert!(LockedVault::open(&f.env, &dest).unwrap().needs_recovery());
    // The recovery key did not change.
    assert!(LockedVault::open(&f.env, &dest)
        .unwrap()
        .recover(PW, &f.recovery)
        .is_ok());
    // The original file is untouched.
    assert!(!f.locked().needs_recovery());
}

/// Restoring keeps the backups: they open with the same password and recovery key, and
/// they may be all that is left of newer changes.
#[test]
fn restoring_keeps_the_backups() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    vault
        .save_item(login("B", "https://b.com", "me", "pw"))
        .unwrap();
    drop(vault);
    let kept = f.backups();
    assert!(kept > 0);
    let restore = f.locked().recover(PW, &f.recovery).unwrap();
    let new_phone = Totp::parse(&restore.enrollment().uri()).unwrap();
    f.clock.advance(30_000);
    let mut vault = restore
        .confirm(&new_phone.code(f.clock.now_ms()), &f.path)
        .unwrap();
    vault
        .save_item(login("C", "https://c.com", "me", "pw"))
        .unwrap();
    drop(vault);
    f.clock.advance(30_000);
    let mut vault = f
        .locked()
        .unlock(PW)
        .unwrap()
        .verify_code(&new_phone.code(f.clock.now_ms()))
        .unwrap();
    vault
        .save_item(login("D", "https://d.com", "me", "pw"))
        .unwrap();
    assert!(
        f.backups() >= kept + 2,
        "older backups survive the restore, the unlock and the saves after it"
    );
    // A real key change still retires them all.
    vault
        .change_master(PW, PW2, &new_phone.code(f.clock.now_ms() + 30_000))
        .unwrap();
    assert_eq!(f.backups(), 0);
}

#[test]
fn restore_in_place_after_losing_the_phone() {
    let (f, vault) = Fixture::new();
    drop(vault);
    let restore = f.locked().recover(PW, &f.recovery).unwrap();
    let new_phone = Totp::parse(&restore.enrollment().uri()).unwrap();
    f.clock.advance(30_000);
    let vault = restore
        .confirm(&new_phone.code(f.clock.now_ms()), &f.path)
        .unwrap();
    drop(vault);
    f.clock.advance(30_000);
    let pending = f.locked().unlock(PW).unwrap();
    let r = pending
        .verify_code(&f.phone.code(f.clock.now_ms()))
        .unwrap_err();
    assert!(r
        .retry
        .unwrap()
        .verify_code(&new_phone.code(f.clock.now_ms()))
        .is_ok());
}

#[test]
fn reset_authenticator() {
    let (f, mut vault) = Fixture::new();
    assert_eq!(
        vault.reset_authenticator_confirm("123456").err(),
        Some(Error::Expired)
    );
    assert_eq!(
        vault
            .reset_authenticator_begin("wrong", &f.next_code())
            .err(),
        Some(Error::WrongPassword)
    );
    assert_eq!(
        vault.reset_authenticator_begin(PW, "000000").err(),
        Some(Error::WrongCode { left: Some(4) }),
        "the current authenticator is needed too"
    );
    let code = f.next_code();
    let new_phone =
        Totp::parse(&vault.reset_authenticator_begin(PW, &code).unwrap().uri()).unwrap();
    assert_eq!(
        vault.reset_authenticator_confirm("000000").err(),
        Some(Error::WrongCode { left: None })
    );
    f.clock.advance(30_000);
    vault
        .reset_authenticator_confirm(&new_phone.code(f.clock.now_ms()))
        .unwrap();
    drop(vault);
    f.clock.advance(30_000);
    let r = f
        .locked()
        .unlock(PW)
        .unwrap()
        .verify_code(&f.phone.code(f.clock.now_ms()))
        .unwrap_err();
    assert!(r
        .retry
        .unwrap()
        .verify_code(&new_phone.code(f.clock.now_ms()))
        .is_ok());
}

/// The old phone ran ahead of the clock and spent the next step; the new phone, set up in
/// the same step, must still work for that next step.
#[test]
fn a_new_authenticator_is_not_held_back_by_the_old_one() {
    let (f, mut vault) = Fixture::new();
    f.clock.advance(30_000);
    let ahead = f.phone.code(f.clock.now_ms() + 30_000);
    let new_phone =
        Totp::parse(&vault.reset_authenticator_begin(PW, &ahead).unwrap().uri()).unwrap();
    vault
        .reset_authenticator_confirm(&new_phone.code(f.clock.now_ms()))
        .unwrap();
    vault
        .confirm_code(&new_phone.code(f.clock.now_ms() + 30_000))
        .unwrap();
}

#[test]
fn code_policies() {
    let (f, mut vault) = Fixture::new();
    let item = vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    // Default: five minutes after the last code.
    assert!(vault.reveal(&item.id, RevealField::Password).is_ok());
    f.clock.advance(5 * MINUTE + 1);
    assert_eq!(
        vault.reveal(&item.id, RevealField::Password).err(),
        Some(Error::CodeRequired)
    );
    assert_eq!(
        vault.copy_value(&item.id, CopyField::Password).err(),
        Some(Error::CodeRequired)
    );
    assert_eq!(
        vault
            .copy_value(&item.id, CopyField::Username)
            .unwrap()
            .as_str(),
        "me"
    );
    vault.confirm_code(&f.next_code()).unwrap();
    assert!(vault.reveal_history(&item.id).is_ok());

    vault
        .set_settings(&SettingsPatch {
            code_for_secrets: Some(CodePolicy::Always),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        vault.reveal(&item.id, RevealField::Password).err(),
        Some(Error::CodeRequired)
    );
    vault.confirm_code(&f.next_code()).unwrap();
    assert_eq!(
        vault.reveal(&item.id, RevealField::Notes).err(),
        Some(Error::NotFound)
    );
    assert!(
        vault.reveal(&item.id, RevealField::Password).is_ok(),
        "a missing field does not spend the code"
    );
    assert_eq!(
        vault.reveal(&item.id, RevealField::Password).err(),
        Some(Error::CodeRequired)
    );

    vault
        .set_settings(&SettingsPatch {
            code_for_secrets: Some(CodePolicy::UnlockOnly),
            ..Default::default()
        })
        .unwrap();
    f.clock.advance(DAY);
    assert!(vault.reveal(&item.id, RevealField::Password).is_ok());

    // Five wrong codes and the vault refuses everything until locked.
    for left in (0..5u8).rev() {
        assert_eq!(
            vault.confirm_code("000000").err(),
            Some(Error::WrongCode { left: Some(left) })
        );
    }
    assert_eq!(
        vault.reveal(&item.id, RevealField::Password).err(),
        Some(Error::Locked)
    );
    assert_eq!(
        vault.save_item(login("B", "https://b.com", "", "x")).err(),
        Some(Error::Locked)
    );
    assert_eq!(
        vault.confirm_code(&f.next_code()).err(),
        Some(Error::Locked)
    );
    let settings = vault.settings();
    drop(vault.lock());
    let vault = f.unlock();
    assert_eq!(vault.settings(), settings, "settings were saved");
}

#[test]
fn items_history_trash_and_purge() {
    let (f, mut vault) = Fixture::new();
    let a = vault
        .save_item(login("A", "https://a.com", "me", "one"))
        .unwrap();
    let mut edit = login("A2", "https://a.com", "me", "two");
    edit.id = Some(a.id.clone());
    edit.notes = Patch::set("note");
    let a2 = vault.save_item(edit).unwrap();
    assert_eq!(
        (a2.title.as_str(), a2.history_count, a2.has_notes),
        ("A2", 1, true)
    );
    let mut keep = login("A2", "https://a.com", "me", "");
    keep.id = Some(a.id.clone());
    keep.password = Patch::Keep;
    let a3 = vault.save_item(keep).unwrap();
    assert!(a3.has_password && a3.has_notes, "Keep leaves secrets alone");
    let history = vault.reveal_history(&a.id).unwrap();
    assert_eq!(history[0].password(), "one");
    let mut missing = login("X", "https://x.com", "", "pw");
    missing.id = Some("no-such-id".into());
    assert_eq!(vault.save_item(missing).err(), Some(Error::NotFound));

    let b = vault
        .save_item(login("B", "https://b.com", "me", "three"))
        .unwrap();
    assert_eq!(
        vault.purge_item(&b.id).err(),
        Some(Error::Invalid("item not deleted"))
    );
    vault.delete_item(&b.id).unwrap();
    assert_eq!(vault.count(), 1);
    assert!(vault.item(&b.id).unwrap().deleted_at.is_some());
    assert!(
        vault.matches("https://b.com").unwrap().is_empty(),
        "deleted items are not offered"
    );
    vault.restore_item(&b.id).unwrap();
    assert_eq!(vault.count(), 2);
    vault.delete_item(&b.id).unwrap();
    vault.purge_item(&b.id).unwrap();
    assert_eq!(vault.item(&b.id).err(), Some(Error::NotFound));

    let c = vault
        .save_item(login("C", "https://c.com", "me", "four"))
        .unwrap();
    vault.delete_item(&c.id).unwrap();
    f.clock.advance(29 * DAY);
    vault
        .save_item(login("D", "https://d.com", "me", "five"))
        .unwrap();
    assert!(vault.item(&c.id).is_ok(), "kept for 30 days");
    drop(vault);
    f.clock.advance(DAY + 1);
    let vault = f.unlock();
    assert_eq!(
        vault.item(&c.id).err(),
        Some(Error::NotFound),
        "purged on the save that opens the vault"
    );
    assert_eq!(vault.items().len(), 2);
}

#[test]
fn item_otp() {
    let (f, mut vault) = Fixture::new();
    let mut input = login("A", "https://a.com", "me", "pw");
    input.otp =
        Patch::set("otpauth://totp/A?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8&period=60");
    let a = vault.save_item(input).unwrap();
    assert!(a.has_otp);
    let otp = vault.otp(&a.id).unwrap();
    assert_eq!(otp.code.len(), 8);
    assert_eq!(otp.period, 60);
    assert_eq!(otp.expires_at, (f.clock.now_ms() / 60_000 + 1) * 60_000);
    assert_eq!(
        vault.copy_value(&a.id, CopyField::Otp).unwrap().as_str(),
        otp.code
    );
    assert!(vault
        .reveal(&a.id, RevealField::Otp)
        .unwrap()
        .starts_with("otpauth://"));
    let b = vault
        .save_item(login("B", "https://b.com", "me", "pw"))
        .unwrap();
    assert_eq!(vault.otp(&b.id).err(), Some(Error::NotFound));
    let mut bad = login("C", "https://c.com", "me", "pw");
    bad.otp = Patch::set("otpauth://hotp/x?secret=GEZDGNBV");
    assert!(vault.save_item(bad).is_err());
}

#[test]
fn bridge_requests() {
    let (f, mut vault) = Fixture::new();
    let gh = vault
        .save_item(login("GitHub", "https://github.com", "me", "pw1"))
        .unwrap();
    let gist = vault
        .save_item(login("Gist", "https://gist.github.com", "alt", "pw2"))
        .unwrap();
    let insecure = vault
        .save_item(login("Old", "http://legacy.example", "me", "pw3"))
        .unwrap();

    let found = vault.matches("https://gist.github.com/x").unwrap();
    assert_eq!(
        found
            .iter()
            .map(|m| (m.id.as_str(), m.exact))
            .collect::<Vec<_>>(),
        vec![(gist.id.as_str(), true), (gh.id.as_str(), false)]
    );
    f.clock.advance(1000);
    let found = vault.matches("https://github.com/").unwrap();
    assert_eq!(found[0].id, gh.id, "exact first");
    vault.fill(&gist.id, "https://github.com/").unwrap();
    let found = vault.matches("https://www.github.com/").unwrap();
    assert_eq!(
        (found[0].id.as_str(), found[1].id.as_str()),
        (gh.id.as_str(), gist.id.as_str()),
        "exact beats recent"
    );
    let found = vault.matches("https://api.github.com/").unwrap();
    assert_eq!(found[0].id, gist.id, "then most recently used");
    assert!(vault
        .matches("https://github.com.evil.example/")
        .unwrap()
        .is_empty());
    assert!(vault.matches("http://github.com/").unwrap().is_empty());
    assert_eq!(
        vault.matches("not a url").err(),
        Some(Error::Invalid("url"))
    );

    let fill = vault.fill(&gh.id, "https://github.com/login").unwrap();
    assert_eq!(
        (fill.username.as_str(), fill.password(), fill.otp.is_none()),
        ("me", "pw1", true)
    );
    assert_eq!(
        serde_json::to_string(&fill).unwrap(),
        r#"{"username":"me","password":"pw1"}"#
    );
    assert_eq!(
        vault.fill(&gh.id, "https://evil.example/").err(),
        Some(Error::Mismatch)
    );
    assert_eq!(
        vault.fill(&gh.id, "http://github.com/").err(),
        Some(Error::Insecure)
    );
    assert_eq!(
        vault.fill("nope", "https://github.com/").err(),
        Some(Error::NotFound)
    );
    assert!(
        vault.fill(&insecure.id, "http://legacy.example/").is_ok(),
        "http item on its own http page"
    );
    assert_eq!(
        vault.otp_for(&gh.id, "https://github.com/").err(),
        Some(Error::NotFound)
    );

    let check = vault
        .check_login("https://github.com/session", "me", "pw1")
        .unwrap();
    assert_eq!(
        (check.action, check.id.as_deref()),
        (CheckAction::None, Some(gh.id.as_str()))
    );
    let check = vault
        .check_login("https://github.com/session", "me", "new")
        .unwrap();
    assert_eq!(
        (check.action, check.id.as_deref()),
        (CheckAction::Update, Some(gh.id.as_str()))
    );
    let check = vault
        .check_login("https://github.com/session", "someone", "pw")
        .unwrap();
    assert_eq!(
        (check.action, check.id.as_deref(), check.title.as_str()),
        (CheckAction::Save, None, "github.com")
    );
    assert_eq!(
        serde_json::to_string(&check).unwrap(),
        r#"{"action":"save","title":"github.com","auto":true}"#
    );

    let id = vault
        .save_login(
            "https://www.example.com/signup?token=abc",
            "",
            "new-user",
            "pw4",
            None,
            false,
        )
        .unwrap()
        .id;
    let saved = vault.item(&id).unwrap();
    assert_eq!(
        (saved.title.as_str(), saved.urls.clone()),
        ("example.com", vec!["https://www.example.com".to_string()])
    );
    vault
        .save_login(
            "https://github.com/",
            "ignored",
            "",
            "pw5",
            Some(&gh.id),
            false,
        )
        .unwrap();
    f.clock.advance(1000);
    assert_eq!(
        vault
            .fill(&gh.id, "https://github.com/")
            .unwrap()
            .password(),
        "pw5"
    );
    assert_eq!(vault.item(&gh.id).unwrap().history_count, 1);
    assert_eq!(
        vault
            .save_login("https://evil.example/", "", "me", "x", Some(&gh.id), false)
            .err(),
        Some(Error::Mismatch)
    );

    assert_eq!(vault.search("GIT").unwrap().len(), 2);
    assert_eq!(vault.search("new-user").unwrap()[0].host, "example.com");
    assert_eq!(
        vault.search("").unwrap()[0].id,
        gh.id,
        "most recently used first"
    );
    assert!(vault.search("nothing like this").unwrap().is_empty());
}

#[test]
fn pairings_are_stored_sealed() {
    let (f, mut vault) = Fixture::new();
    let key = PairingKey::from_slice(&[42u8; 32]).unwrap();
    let id = "0123456789abcdef0123456789abcdef";
    vault.add_pairing(id, "Chrome", &key).unwrap();
    assert_eq!(
        vault.add_pairing("other", "", &key).err(),
        Some(Error::Invalid("browser name"))
    );
    for bad in ["", id, "a b", "../x", &"a".repeat(65)] {
        assert_eq!(
            vault.add_pairing(bad, "Edge", &key).err(),
            Some(Error::Invalid("pairing id")),
            "{bad:?}"
        );
    }
    assert_eq!(vault.pairings().len(), 1);
    vault.touch_pairing(id).unwrap();
    let listed = vault.pairings();
    assert_eq!(
        (listed[0].name.as_str(), listed[0].last_seen.is_some()),
        ("Chrome", true)
    );
    assert!(!f.file().windows(32).any(|w| w == [42u8; 32]));
    drop(vault.lock());
    let mut vault = f.unlock();
    assert_eq!(vault.pairing_key(id).unwrap().expose(), &[42u8; 32]);
    assert_eq!(vault.pairings()[0].id, id);
    vault.forget_pairing(id).unwrap();
    assert_eq!(vault.pairing_key(id).err(), Some(Error::NotFound));
    assert_eq!(vault.forget_pairing(id).err(), Some(Error::NotFound));
}

#[test]
fn import_with_duplicates() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("GitHub", "https://github.com", "me", "pw1"))
        .unwrap();
    let csv = "name,url,username,password,note\n\
               GitHub,https://github.com/login,me,pw1,\n\
               Gist,https://gist.github.com,me,pw1,\n\
               Mail,https://mail.example,me,pw2,\n\
               Mail again,https://mail.example/inbox,me,pw2,\n\
               Bank,https://bank.example,me,pw3,hello\n";
    let plan = vault.import_prepare(csv.as_bytes()).unwrap();
    let preview = plan.preview("export.csv");
    assert_eq!(
        (preview.total, preview.fresh, preview.duplicates),
        (5, 2, 3)
    );
    assert_eq!(preview.source, "Chrome");
    assert_eq!(
        serde_json::to_string(&preview).unwrap(),
        r#"{"file":"export.csv","source":"Chrome","total":5,"fresh":2,"duplicates":3,"skipped":[]}"#
    );
    assert_eq!(vault.import_commit(plan).unwrap(), 2);
    assert_eq!(vault.count(), 3);
    let bank = vault
        .items()
        .into_iter()
        .find(|i| i.title == "Bank")
        .unwrap();
    assert!(bank.has_notes);
    assert_eq!(
        vault
            .reveal(&bank.id, RevealField::Password)
            .unwrap()
            .as_str(),
        "pw3"
    );
    let again = vault.import_prepare(csv.as_bytes()).unwrap().preview("x");
    assert_eq!(again.fresh, 0);

    let plan = vault.import_prepare(csv.as_bytes()).unwrap();
    drop(vault.lock());
    let mut vault = f.unlock();
    assert_eq!(
        vault.import_commit(plan).err(),
        Some(Error::Expired),
        "a plan dies with its session"
    );
    assert!(vault.import_prepare(b"").is_err());
}

#[test]
fn export_copy_opens_like_the_vault() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    let dest = f.dir.join("export").join("copy.obsk");
    vault.export_copy(&dest).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), f.file());
    assert!(
        !dest.parent().unwrap().join("backups").exists(),
        "exports keep no backups"
    );
    drop(vault);
    let code = f.next_code();
    let copy = LockedVault::open(&f.fresh_env(), &dest)
        .unwrap()
        .unlock(PW)
        .unwrap()
        .verify_code(&code)
        .unwrap();
    assert_eq!(copy.count(), 1);
}

#[test]
fn backups_rotate_on_save() {
    let (f, mut vault) = Fixture::new();
    for n in 0..25 {
        f.clock.advance(1000);
        vault
            .save_item(login(&format!("I{n}"), "https://a.com", "me", "pw"))
            .unwrap();
    }
    assert_eq!(f.backups(), 20, "newest 20, all from today");
    let names: Vec<PathBuf> = std::fs::read_dir(f.dir.join("backups"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    let newest = names.iter().max().unwrap();
    // The newest backup is the vault as it was before the last save.
    let backup = format::parse(&std::fs::read(newest).unwrap()).unwrap();
    let code = f.next_code();
    let old = LockedVault::from_parts(f.fresh_env(), newest.clone(), backup)
        .unlock(PW)
        .unwrap()
        .verify_code(&code)
        .unwrap();
    assert_eq!(old.count(), 24);
}

#[test]
fn master_passwords_are_scored_as_argon2_sees_them() {
    // Typed with a full-width IME, this is `password123` once NFKC has run.
    let wide =
        "\u{ff50}\u{ff41}\u{ff53}\u{ff53}\u{ff57}\u{ff4f}\u{ff52}\u{ff44}\u{ff11}\u{ff12}\u{ff13}";
    assert_eq!(crate::strength::strength(wide).score, 0);
    let (f, mut vault) = Fixture::new();
    assert_eq!(
        Setup::begin_with_test_kdf(&f.env, wide).err(),
        Some(Error::WeakPassword)
    );
    assert_eq!(
        vault.change_master(PW, wide, &f.next_code()).err(),
        Some(Error::WeakPassword)
    );
}

#[test]
fn import_never_drops_a_row_silently() {
    let (_f, mut vault) = Fixture::new();
    let long = "\u{5bc6}".repeat(1000);
    let csv = format!("name,url,username,password\n{long},https://a.com,me,pw1\n");
    let plan = vault.import_prepare(csv.as_bytes()).unwrap();
    assert_eq!(plan.preview("x").total, 1);
    assert_eq!(vault.import_commit(plan).unwrap(), 1);
    // A row no item can hold is named, and the rest still imports.
    let huge = "x".repeat(5000);
    let csv = format!(
        "name,url,username,password\nA,https://b.com,me,pw2\n,,,lonely password\nBig,https://c.com,me,{huge}\n"
    );
    let plan = vault.import_prepare(csv.as_bytes()).unwrap();
    let preview = plan.preview("x");
    assert_eq!(
        preview.skipped,
        vec!["Row 3".to_string(), "Big".to_string()]
    );
    assert_eq!(
        (preview.total, preview.fresh, preview.duplicates),
        (3, 1, 0)
    );
    assert_eq!(
        serde_json::to_value(&preview).unwrap()["skipped"],
        serde_json::json!(["Row 3", "Big"])
    );
    assert_eq!(vault.import_commit(plan).unwrap(), 1);
    assert_eq!(vault.count(), 2);
    // Long titles are cut, and a file of bad rows lists a hundred of them.
    let mut csv = String::from("name,url,username,password\n");
    for n in 0..150 {
        csv.push_str(&format!("{}{n},,,{huge}\n", "T".repeat(100)));
    }
    let preview = vault.import_prepare(csv.as_bytes()).unwrap().preview("x");
    assert_eq!(
        (preview.total, preview.fresh, preview.skipped.len()),
        (150, 0, 100)
    );
    assert!(preview.skipped.iter().all(|n| n.chars().count() == 60));
}
