//! Files from older versions, a disk that refuses to save, codes under the throttle,
//! and backups left over from a key change.

use super::tests::{login, Fixture, PW, PW2, T0};
use super::*;
use crate::clock::{Clock, ManualClock, DAY};
use crate::device::{DeviceError, DeviceKey, Provider};
use crate::keys::DeviceSecret;
use crate::settings::CodePolicy;
use crate::store::tests::TempDir;
use crate::totp::Totp;
use std::sync::Arc;

/// Written by the version before `autoSave`, `defaultEmail` and recent passwords, with
/// the device below and the password `PW`. See `older_vault_opens_with_defaults`.
const OLDER: &[u8] = include_bytes!("../../tests/fixtures/older-vault.bin");
const OLDER_TOTP: &str = "MDTCCG4WGHKKQWGHYN6J3CQLJWWBS76F";
const OLDER_RECOVERY: &str = "97ZQ-HJV8-Y88Q-Y5MT-ZPTE-NZ63-80EQ-Z3V3";
const OLDER_GITHUB: &str = "37772b23-f65a-40cb-bf9a-2b68b2fd96ba";

/// The computer the fixture was sealed on. It seals in the clear: test data only.
struct FixtureDevice;

impl DeviceKey for FixtureDevice {
    fn id(&self) -> String {
        "fixture-pc".into()
    }

    fn provider(&self) -> Provider {
        Provider::Tpm
    }

    fn seal(&self, secret: &DeviceSecret) -> Result<Vec<u8>, DeviceError> {
        Ok(secret.expose().to_vec())
    }

    fn unseal(&self, sealed: &[u8]) -> Result<DeviceSecret, DeviceError> {
        DeviceSecret::from_slice(sealed).map_err(|_| DeviceError::NotHere)
    }
}

#[test]
fn older_vault_opens_with_defaults() {
    let dir = TempDir::new();
    let path = dir.join("vault.obsk");
    std::fs::write(&path, OLDER).unwrap();
    let clock = Arc::new(ManualClock::new(T0 + 60_000));
    let env = Env::new(Arc::new(FixtureDevice), clock.clone());
    let phone = Totp::parse(OLDER_TOTP).unwrap();

    let locked = LockedVault::open(&env, &path).unwrap();
    assert!(!locked.needs_recovery());
    let mut vault = locked
        .unlock(PW)
        .unwrap()
        .verify_code(&phone.code(clock.now_ms()))
        .unwrap();
    let settings = vault.settings();
    assert!(settings.auto_save, "new setting, on");
    assert_eq!(settings.default_email, "");
    assert!(!settings.autofill, "kept as stored");
    assert_eq!(settings.auto_lock_minutes, 15);
    assert_eq!(settings.clipboard_seconds, 45);
    assert_eq!(settings.code_for_secrets, CodePolicy::UnlockOnly);
    assert!(vault.generated().is_empty());
    assert_eq!(vault.entry(OLDER_GITHUB).unwrap().auto_saved_at, None);

    let items = vault.items();
    assert_eq!(
        items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
        ["GitHub", "Wifi"]
    );
    let github = vault.item(OLDER_GITHUB).unwrap();
    assert_eq!(github.username, "ana@example.com");
    assert!(github.favorite && github.has_otp && github.has_notes);
    assert_eq!(
        vault
            .reveal(OLDER_GITHUB, RevealField::Password)
            .unwrap()
            .as_str(),
        "second-Pa55word!"
    );
    assert_eq!(
        vault.reveal_history(OLDER_GITHUB).unwrap()[0].password(),
        "first-Pa55word!"
    );
    let wifi = items.iter().find(|i| i.title == "Wifi").unwrap().id.clone();
    assert_eq!(
        vault.reveal(&wifi, RevealField::Notes).unwrap().as_str(),
        "door code 4711"
    );
    assert_eq!(
        vault.pairing_key("fixture-browser").unwrap().expose(),
        &[7u8; 32]
    );

    // It saves in the new format and opens again, new fields included.
    vault.remember_generated(None, "Gen-Pa55").unwrap();
    vault
        .save_item(login("New", "https://new.example.com", "me", "pw"))
        .unwrap();
    assert!(!vault.save_failed());
    drop(vault.lock());
    clock.advance(30_000);
    let vault = LockedVault::open(&env, &path)
        .unwrap()
        .unlock(PW)
        .unwrap()
        .verify_code(&phone.code(clock.now_ms()))
        .unwrap();
    assert_eq!(vault.items().len(), 3);
    assert_eq!(vault.generated().len(), 1);
    drop(vault);
    // The recovery key from before still works on another computer.
    let laptop = Env::new(Arc::new(crate::device::MemoryDevice::new("laptop")), clock);
    assert!(LockedVault::open(&laptop, &path)
        .unwrap()
        .recover(PW, OLDER_RECOVERY)
        .is_ok());
}

/// A file where the backups folder goes: every save fails, reading still works.
fn break_disk(f: &Fixture) {
    let backups = f.dir.join("backups");
    let _ = std::fs::remove_dir_all(&backups);
    std::fs::write(&backups, b"in the way").unwrap();
}

fn mend_disk(f: &Fixture) {
    std::fs::remove_file(f.dir.join("backups")).unwrap();
}

#[test]
fn a_failing_disk_does_not_keep_the_owner_out() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    drop(vault.lock());
    break_disk(&f);

    let first = f.next_code();
    let mut vault = f.locked().unlock(PW).unwrap().verify_code(&first).unwrap();
    assert!(vault.save_failed());
    assert_eq!(vault.items().len(), 1);
    // The code is spent all the same, in this session and after locking.
    assert_eq!(
        vault.confirm_code(&first).err(),
        Some(Error::WrongCode { left: Some(4) })
    );
    drop(vault.lock());
    let r = f
        .locked()
        .unlock(PW)
        .unwrap()
        .verify_code(&first)
        .unwrap_err();
    assert_eq!(r.error, Error::WrongCode { left: Some(4) });

    // Changes say they failed and change nothing. Recent passwords are kept in memory.
    let second = f.next_code();
    let mut vault = r.retry.unwrap().verify_code(&second).unwrap();
    assert!(vault.save_failed());
    assert!(vault
        .save_item(login("B", "https://b.com", "me", "pw"))
        .is_err());
    assert_eq!(vault.items().len(), 1);
    vault.remember_generated(None, "Gen-Pa55").unwrap();
    assert_eq!(vault.generated().len(), 1);

    // Once the disk works, the next save clears the flag and writes what was kept.
    mend_disk(&f);
    vault
        .save_item(login("B", "https://b.com", "me", "pw"))
        .unwrap();
    assert!(!vault.save_failed());
    drop(vault.lock());
    // A new process knows only the file, and it refuses the last code too.
    let r = LockedVault::open(&f.fresh_env(), &f.path)
        .unwrap()
        .unlock(PW)
        .unwrap()
        .verify_code(&second)
        .unwrap_err();
    assert_eq!(r.error, Error::WrongCode { left: Some(4) });
    let vault = r.retry.unwrap().verify_code(&f.next_code()).unwrap();
    assert_eq!(vault.generated().len(), 1);
    assert_eq!(vault.items().len(), 2);
}

#[test]
fn codes_count_towards_the_wait_and_only_opening_clears_it() {
    let (f, vault) = Fixture::new();
    drop(vault.lock());
    let code = f.next_code();
    let locked = f.locked();
    let mut pending = locked.unlock(PW).unwrap();
    for left in (1..5u8).rev() {
        let r = pending.verify_code("000000").unwrap_err();
        assert_eq!(r.error, Error::WrongCode { left: Some(left) });
        pending = *r.retry.unwrap();
    }
    assert_eq!(locked.unlock("wrong").err(), Some(Error::WrongPassword));
    assert_eq!(f.env.retry_at(), None, "five are free");
    // The right password gives its own try back and clears nothing.
    let pending = locked.unlock(PW).unwrap();
    assert_eq!(f.env.retry_at(), None);
    let r = pending.verify_code("000000").unwrap_err();
    let retry_at = f.clock.now_ms() + 5_000;
    assert_eq!(f.env.retry_at(), Some(retry_at));
    // Even the right code waits.
    let r = r.retry.unwrap().verify_code(&code).unwrap_err();
    assert_eq!(r.error, Error::Throttled { retry_at });
    f.clock.set(retry_at);
    let mut vault = r.retry.unwrap().verify_code(&code).unwrap();
    assert_eq!(f.env.retry_at(), None, "opening starts the count again");

    // Codes asked for in the open vault count as well.
    for left in (0..5u8).rev() {
        assert_eq!(
            vault.confirm_code("000000").err(),
            Some(Error::WrongCode { left: Some(left) })
        );
    }
    assert_eq!(vault.confirm_code(&code).err(), Some(Error::Locked));
    drop(vault.lock());
    assert_eq!(f.env.retry_at(), None);
    assert_eq!(locked.unlock("wrong").err(), Some(Error::WrongPassword));
    assert!(f.env.retry_at().is_some());
}

#[test]
fn backups_under_an_old_key_go_and_nothing_else() {
    let (f, mut vault) = Fixture::new();
    vault
        .save_item(login("A", "https://a.com", "me", "pw"))
        .unwrap();
    let old_file = f.file();
    let (g, other) = Fixture::new();
    drop(other);
    let backups = f.dir.join("backups");
    let theirs = backups.join(store::backup_name("vault", T0 - DAY));
    let junk = backups.join(store::backup_name("vault", T0 - 2 * DAY));
    std::fs::write(&theirs, g.file()).unwrap();
    std::fs::write(&junk, b"not a vault").unwrap();

    vault.change_master(PW, PW2, &f.next_code()).unwrap();
    assert!(theirs.exists(), "another vault's backup stays");
    assert!(junk.exists(), "a file that is not a vault stays");
    assert_eq!(f.backups(), 2);

    // An old copy that turns up later goes at the next unlock.
    let late = backups.join(store::backup_name("vault", T0 - 3 * DAY));
    std::fs::write(&late, &old_file).unwrap();
    drop(vault.lock());
    drop(f.unlock_with(PW2));
    assert!(!late.exists());
    assert!(theirs.exists() && junk.exists());
}

#[cfg(windows)]
#[test]
fn a_backup_held_open_during_a_key_change_goes_as_soon_as_it_can() {
    use crate::store::tests::hold;
    let (f, mut vault) = Fixture::new();
    for n in 0..3 {
        vault
            .save_item(login(&format!("{n}"), "https://a.com", "me", "pw"))
            .unwrap();
    }
    let list = |f: &Fixture| -> Vec<std::path::PathBuf> {
        let mut paths: Vec<_> = std::fs::read_dir(f.dir.join("backups"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        paths.sort();
        paths
    };
    let before = list(&f);
    assert!(before.len() >= 2);

    // Held at the next save: it goes at the save after.
    let held = hold(&before[0]);
    vault.change_master(PW, PW2, &f.next_code()).unwrap();
    assert!(before[0].exists());
    assert!(before[1..].iter().all(|p| !p.exists()));
    drop(held);
    vault
        .save_item(login("next", "https://a.com", "me", "pw"))
        .unwrap();
    assert!(!before[0].exists());

    // Held until the vault is closed: it goes at the next unlock.
    let before = list(&f);
    let held = hold(&before[0]);
    vault.change_master(PW2, PW, &f.next_code()).unwrap();
    assert!(before[0].exists());
    drop(vault.lock());
    drop(held);
    drop(f.unlock());
    assert!(!before[0].exists());
    for path in list(&f) {
        let header = store::read_header(&path).unwrap();
        let current = format::parse(&f.file()).unwrap().header;
        assert_eq!(header.kdf.salt.0, current.kdf.salt.0);
    }
}
