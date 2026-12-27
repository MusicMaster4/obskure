//! Atomic writes with verification, and backup rotation.
//!
//! A save writes a temp file beside the vault, flushes it, reads it back and
//! checks it decrypts, copies the current vault into `backups\`, then renames
//! the temp file over the vault. A crash at any point leaves either the old
//! vault or the new one in place, never a mix.

use crate::clock::DAY;
use crate::crypto::random_array;
use crate::error::{Error, Result};
use crate::format::{self, Header, MAX_FILE, PREFIX};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const KEEP_NEWEST: usize = 20;
const KEEP_DAYS: u64 = 30;
const TEMP_MARK: &str = ".tmp-";
const BACKUP_DIR: &str = "backups";
// Waits of 50, 100, 200, 400 and 800 ms before the last try.
const REPLACE_RETRIES: u32 = 5;
const FIRST_WAIT: Duration = Duration::from_millis(50);

/// Reads a vault file, refusing anything larger than the format allows
/// before reading it.
pub(crate) fn read(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    let limit = u64::try_from(MAX_FILE).unwrap_or(u64::MAX);
    if file.metadata()?.len() > limit {
        return Err(Error::Corrupt);
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FILE {
        return Err(Error::Corrupt);
    }
    Ok(bytes)
}

/// A temp file holding the next version of the vault, not yet in place.
/// Dropping it without `commit` deletes it.
pub(crate) struct Staged {
    temp: PathBuf,
    dest: PathBuf,
}

pub(crate) fn stage(dest: &Path, bytes: &[u8]) -> Result<Staged> {
    let dir = parent(dest);
    fs::create_dir_all(&dir)?;
    remove_stale_temps(dest);
    let tag: [u8; 8] = random_array()?;
    let temp = dir.join(format!(
        ".{}{}{}",
        file_name(dest),
        TEMP_MARK,
        data_encoding::HEXLOWER.encode(&tag)
    ));
    let staged = Staged {
        temp,
        dest: dest.to_path_buf(),
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged.temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(staged)
}

impl Staged {
    pub(crate) fn path(&self) -> &Path {
        &self.temp
    }

    /// Backs up the current file when `backup_at` is set, then renames the temp file over it.
    pub(crate) fn commit(self, backup_at: Option<u64>) -> Result<()> {
        if let Some(now) = backup_at.filter(|_| self.dest.exists()) {
            backup(&self.dest, now)?;
        }
        replace(&self.temp, &self.dest)?;
        sync_dir(&parent(&self.dest));
        Ok(())
    }
}

/// Renames `temp` over `dest`. Windows refuses while another program (a scanner,
/// a backup or sync tool) has either file open without sharing delete, so a
/// refusal is retried for about a second and a half before it is reported.
fn replace(temp: &Path, dest: &Path) -> io::Result<()> {
    let mut wait = FIRST_WAIT;
    for _ in 0..REPLACE_RETRIES {
        match fs::rename(temp, dest) {
            Err(e) if held_by_another_program(&e) => {
                std::thread::sleep(wait);
                wait *= 2;
            }
            done => return done,
        }
    }
    fs::rename(temp, dest)
}

// ERROR_ACCESS_DENIED arrives as PermissionDenied; 32 and 33 are sharing and lock violations.
fn held_by_another_program(e: &io::Error) -> bool {
    cfg!(windows)
        && (e.kind() == ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(32 | 33)))
}

impl Drop for Staged {
    fn drop(&mut self) {
        // After a successful commit the temp path no longer exists.
        let _ = fs::remove_file(&self.temp);
    }
}

/// Stages `bytes`, reads them back from disk, lets `verify` check them, then commits.
pub(crate) fn save(
    dest: &Path,
    bytes: &[u8],
    backup_at: Option<u64>,
    verify: impl FnOnce(&[u8]) -> Result<()>,
) -> Result<()> {
    let staged = stage(dest, bytes)?;
    let reread = read(staged.path())?;
    verify(&reread)?;
    staged.commit(backup_at)
}

/// Reads only the header of a vault file.
pub(crate) fn read_header(path: &Path) -> Result<Header> {
    let mut file = File::open(path)?;
    let mut prefix = [0u8; PREFIX];
    file.read_exact(&mut prefix).map_err(|_| Error::Corrupt)?;
    let mut header = vec![0u8; format::header_len(&prefix)?];
    file.read_exact(&mut header).map_err(|_| Error::Corrupt)?;
    format::parse_header(&header)
}

/// Deletes the backups of `vault` whose header `stale` picks. A file that is not a
/// vault is left alone. True when every stale backup is gone.
pub(crate) fn remove_backups_where(vault: &Path, stale: impl Fn(&Header) -> bool) -> Result<bool> {
    let mut done = true;
    for (path, _) in list_backups(vault)? {
        match read_header(&path) {
            Ok(header) if stale(&header) => done &= fs::remove_file(&path).is_ok(),
            Ok(_) | Err(Error::Corrupt) => {}
            // Held open or unreadable for now: judge it next time.
            Err(_) => done = false,
        }
    }
    Ok(done)
}

fn backup(vault: &Path, now: u64) -> Result<()> {
    let dir = parent(vault).join(BACKUP_DIR);
    fs::create_dir_all(&dir)?;
    let stem = stem(vault);
    let mut at = now;
    let mut target = dir.join(backup_name(&stem, at));
    while target.exists() {
        at += 1;
        target = dir.join(backup_name(&stem, at));
    }
    remove_temps_in(&dir, ".");
    let temp = dir.join(format!(".{}{}", file_name(&target), TEMP_MARK));
    fs::copy(vault, &temp)?;
    // Flushing needs write access on Windows.
    OpenOptions::new().write(true).open(&temp)?.sync_all()?;
    fs::rename(&temp, &target)?;
    // Pruning is housekeeping and must never cost a save. A backup another
    // program holds open is pruned by a later save.
    if let Ok(backups) = list_backups(vault) {
        for old in to_delete(&backups, now) {
            let _ = fs::remove_file(old);
        }
    }
    Ok(())
}

/// Keep the newest 20, and the newest of each of the last 30 days.
pub(crate) fn to_delete(backups: &[(PathBuf, u64)], now: u64) -> Vec<PathBuf> {
    let mut sorted: Vec<&(PathBuf, u64)> = backups.iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    let today = now / DAY;
    let mut days_kept = Vec::new();
    let mut delete = Vec::new();
    for (i, (path, at)) in sorted.into_iter().enumerate() {
        let day = at / DAY;
        let recent_day = day + KEEP_DAYS > today && !days_kept.contains(&day);
        if recent_day {
            days_kept.push(day);
        }
        if i >= KEEP_NEWEST && !recent_day {
            delete.push(path.clone());
        }
    }
    delete
}

fn list_backups(vault: &Path) -> Result<Vec<(PathBuf, u64)>> {
    let dir = parent(vault).join(BACKUP_DIR);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let stem = stem(vault);
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(at) = name.to_str().and_then(|n| parse_backup_name(&stem, n)) {
            out.push((entry.path(), at));
        }
    }
    Ok(out)
}

/// `vault-20261227-101530-123.obsk`, in UTC, so names sort by time.
pub(crate) fn backup_name(stem: &str, at: u64) -> String {
    let (y, mo, d) = civil_from_days(at / DAY);
    let ms_of_day = at % DAY;
    let (h, mi, s, ms) = (
        ms_of_day / 3_600_000,
        ms_of_day / 60_000 % 60,
        ms_of_day / 1000 % 60,
        ms_of_day % 1000,
    );
    format!("{stem}-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}-{ms:03}.obsk")
}

pub(crate) fn parse_backup_name(stem: &str, name: &str) -> Option<u64> {
    let rest = name
        .strip_prefix(stem)?
        .strip_prefix('-')?
        .strip_suffix(".obsk")?;
    let parts: Vec<&str> = rest.split('-').collect();
    let [date, time, ms] = parts.as_slice() else {
        return None;
    };
    if date.len() != 8 || time.len() != 6 || ms.len() != 3 {
        return None;
    }
    let num = |s: &str| -> Option<u64> {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse().ok())
            .flatten()
    };
    let (y, mo, d) = (num(&date[..4])?, num(&date[4..6])?, num(&date[6..])?);
    let (h, mi, s) = (num(&time[..2])?, num(&time[2..4])?, num(&time[4..])?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 59 {
        return None;
    }
    let days = days_from_civil(y, mo, d)?;
    Some(days * DAY + h * 3_600_000 + mi * 60_000 + s * 1000 + num(ms)?)
}

// Howard Hinnant's civil calendar algorithms, for dates after 1970.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    (y, m, d)
}

fn days_from_civil(y: u64, m: u64, d: u64) -> Option<u64> {
    let y = if m <= 2 { y.checked_sub(1)? } else { y };
    let era = y / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe).checked_sub(719_468)
}

/// Temp files only outlive a save when the process died mid-way.
fn remove_stale_temps(dest: &Path) {
    remove_temps_in(&parent(dest), &format!(".{}{}", file_name(dest), TEMP_MARK));
}

fn remove_temps_in(dir: &Path, prefix: &str) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let is_temp = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(prefix) && n.contains(TEMP_MARK));
        if is_temp {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn parent(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "vault".into())
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "vault".into())
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fresh folder under the system temp dir, removed on drop.
    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
            let tag: [u8; 8] = random_array().unwrap();
            let path = std::env::temp_dir().join(format!(
                "obskure-core-test-{}",
                data_encoding::HEXLOWER.encode(&tag)
            ));
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }

        pub(crate) fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const T0: u64 = 1_798_329_600_000; // 2026-12-27 00:00:00 UTC

    #[test]
    fn names_round_trip() {
        assert_eq!(backup_name("vault", T0), "vault-20261227-000000-000.obsk");
        assert_eq!(backup_name("vault", 0), "vault-19700101-000000-000.obsk");
        assert_eq!(
            backup_name("vault", 951_782_400_000 + 3_723_004),
            "vault-20000229-010203-004.obsk"
        );
        for at in [0, T0, T0 + 86_399_999, 4_102_444_800_000, 951_782_400_000] {
            assert_eq!(
                parse_backup_name("vault", &backup_name("vault", at)),
                Some(at)
            );
        }
        for bad in [
            "vault-20261227-000000.obsk",
            "vault-20261327-000000-000.obsk",
            "vault-2026122x-000000-000.obsk",
            "other-20261227-000000-000.obsk",
            "vault-20261227-000000-000.obsk.tmp",
            "vault-+0261227-000000-000.obsk",
        ] {
            assert_eq!(parse_backup_name("vault", bad), None, "{bad}");
        }
    }

    #[test]
    fn rotation_keeps_twenty_newest_and_one_a_day() {
        let mut backups = Vec::new();
        // 40 days, three backups a day.
        for day in 0..40u64 {
            for hour in [8u64, 12, 18] {
                let at = T0 - day * DAY + hour * 3_600_000;
                backups.push((PathBuf::from(backup_name("vault", at)), at));
            }
        }
        let now = T0 + 20 * 3_600_000;
        let delete = to_delete(&backups, now);
        let kept: Vec<u64> = backups
            .iter()
            .filter(|(p, _)| !delete.contains(p))
            .map(|(_, t)| *t)
            .collect();
        let mut newest: Vec<u64> = backups.iter().map(|(_, t)| *t).collect();
        newest.sort_unstable_by(|a, b| b.cmp(a));
        for t in &newest[..20] {
            assert!(kept.contains(t));
        }
        for day in 0..30u64 {
            let last_of_day = T0 - day * DAY + 18 * 3_600_000;
            assert!(kept.contains(&last_of_day), "day {day}");
        }
        assert!(kept
            .iter()
            .all(|t| *t + 30 * DAY > now || newest[..20].contains(t)));
        // 20 newest cover the first 7 days (3 a day), plus days 7..30 one each.
        assert_eq!(kept.len(), 20 + 23);
    }

    #[test]
    fn save_replaces_and_backs_up() {
        let dir = TempDir::new();
        let vault = dir.join("vault.obsk");
        save(&vault, b"one", Some(T0), |b| {
            if b == b"one" {
                Ok(())
            } else {
                Err(Error::Corrupt)
            }
        })
        .unwrap();
        assert_eq!(fs::read(&vault).unwrap(), b"one");
        assert!(list_backups(&vault).unwrap().is_empty());
        save(&vault, b"two", Some(T0 + 1), |_| Ok(())).unwrap();
        assert_eq!(fs::read(&vault).unwrap(), b"two");
        let backups = list_backups(&vault).unwrap();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(&backups[0].0).unwrap(), b"one");
        assert_eq!(remove_backups_where(&vault, |_| true), Ok(true));
        assert_eq!(
            list_backups(&vault).unwrap().len(),
            1,
            "a file that is not a vault is never judged stale"
        );
    }

    #[test]
    fn failed_verify_leaves_vault_alone() {
        let dir = TempDir::new();
        let vault = dir.join("vault.obsk");
        save(&vault, b"one", Some(T0), |_| Ok(())).unwrap();
        let err = save(&vault, b"two", Some(T0 + 1), |_| Err(Error::Corrupt)).unwrap_err();
        assert_eq!(err, Error::Corrupt);
        assert_eq!(fs::read(&vault).unwrap(), b"one");
        let names: Vec<String> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.contains(TEMP_MARK)), "{names:?}");
        assert!(list_backups(&vault).unwrap().is_empty());
    }

    #[test]
    fn crash_between_temp_and_replace() {
        let dir = TempDir::new();
        let vault = dir.join("vault.obsk");
        save(&vault, b"one", Some(T0), |_| Ok(())).unwrap();
        let staged = stage(&vault, b"two").unwrap();
        let temp = staged.path().to_path_buf();
        // A crash runs no destructor.
        std::mem::forget(staged);
        assert!(temp.exists());
        assert_eq!(fs::read(&vault).unwrap(), b"one");
        save(&vault, b"three", Some(T0 + 1), |_| Ok(())).unwrap();
        assert!(!temp.exists(), "stale temp cleaned on the next save");
        assert_eq!(fs::read(&vault).unwrap(), b"three");
    }

    /// Opens `path` the way a scanner or backup tool might: sharing read, not delete.
    #[cfg(windows)]
    pub(crate) fn hold(path: &Path) -> File {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_backup_that_cannot_be_pruned_does_not_block_saving() {
        let dir = TempDir::new();
        let vault = dir.join("vault.obsk");
        for n in 0..=KEEP_NEWEST as u64 {
            save(&vault, format!("v{n}").as_bytes(), Some(T0 + n), |_| Ok(())).unwrap();
        }
        let backups = list_backups(&vault).unwrap();
        assert_eq!(backups.len(), KEEP_NEWEST);
        let oldest = backups.iter().min_by_key(|(_, at)| *at).unwrap().0.clone();
        let held = hold(&oldest);
        save(&vault, b"next", Some(T0 + 100), |_| Ok(())).unwrap();
        assert_eq!(fs::read(&vault).unwrap(), b"next");
        drop(held);
        save(&vault, b"after", Some(T0 + 101), |_| Ok(())).unwrap();
        assert_eq!(
            list_backups(&vault).unwrap().len(),
            KEEP_NEWEST,
            "pruned once free"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_vault_held_open_for_a_moment_is_still_replaced() {
        let dir = TempDir::new();
        let vault = dir.join("vault.obsk");
        save(&vault, b"one", Some(T0), |_| Ok(())).unwrap();
        let held = hold(&vault);
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(held);
        });
        let saved = save(&vault, b"two", Some(T0 + 1), |_| Ok(()));
        release.join().unwrap();
        saved.unwrap();
        assert_eq!(fs::read(&vault).unwrap(), b"two");

        // Held for good: the save fails and leaves the vault and no temp behind.
        let held = hold(&vault);
        let saved = save(&vault, b"three", Some(T0 + 2), |_| Ok(()));
        drop(held);
        assert!(saved.is_err());
        assert_eq!(fs::read(&vault).unwrap(), b"two");
        let temps = fs::read_dir(&dir.0)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(TEMP_MARK)
            })
            .count();
        assert_eq!(temps, 0);
    }

    #[test]
    fn read_refuses_oversized_files() {
        let dir = TempDir::new();
        let path = dir.join("big.obsk");
        let file = File::create(&path).unwrap();
        file.set_len(u64::try_from(MAX_FILE).unwrap() + 1).unwrap();
        drop(file);
        assert_eq!(read(&path).unwrap_err(), Error::Corrupt);
        assert_eq!(
            read(&dir.join("missing.obsk")).unwrap_err(),
            Error::Io(std::io::ErrorKind::NotFound)
        );
    }
}
