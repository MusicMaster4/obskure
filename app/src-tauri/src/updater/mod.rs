//! Updates: a signed `release.json` fetched by `gh` or `curl.exe`, an installer checked
//! against it with the file held open, started only on click.

pub mod fetch;
pub mod install;

use crate::error::{ApiError, ApiResult, Code};
use fetch::{Failure, Ran, Tools};
use install::Launch;
use obskure_core::{verify_installer, verify_manifest, Channel, Manifest, Version};
use serde::Serialize;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// From `docs/IDS.md`. The public key is the only trust anchor.
pub const REPO: &str = "MusicMaster4/obskure";
pub const PUBLIC_KEY: &str = "RWQGxUSoYzDyENME1Qnabd31my9ILmAg5R4OCerdEa26La+SSYqBfDLl";
const TESTING_TAG: &str = "channel-testing";
const MANIFEST: &str = "release.json";
const SIGNATURE: &str = "release.json.sig";
const MAX_MANIFEST: u64 = 64 * 1024;
const MAX_SIGNATURE: u64 = 4 * 1024;
const EVERY_MS: u64 = 6 * 60 * 60 * 1000;

/// The `UpdateStatus` of `app/src/lib/api.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum UpdateStatus {
    Idle { checked_at: Option<u64> },
    Checking { checked_at: Option<u64> },
    Current { checked_at: Option<u64> },
    Available { version: String, notes: String },
    Downloading { version: String },
    Installing { version: String },
    Error { code: Code },
}

impl UpdateStatus {
    fn available(m: &Manifest) -> UpdateStatus {
        UpdateStatus::Available {
            version: m.version.to_string(),
            notes: m.notes.clone(),
        }
    }
}

/// What the updater needs from the app.
pub trait UpdateHost: Send + Sync {
    fn status(&self, status: &UpdateStatus);
    fn launch(&self, installer: &Path) -> Launch;
    /// The installer runs: lock and quit.
    fn launched(&self);
}

pub struct Config {
    pub repo: &'static str,
    pub public_key: &'static str,
    pub current: Version,
    pub tools: Tools,
    /// A folder only this app uses; emptied at start.
    pub work: PathBuf,
    pub manifest_time: Duration,
    pub installer_time: Duration,
}

impl Config {
    pub fn new(current: Version, work: PathBuf) -> Config {
        Config {
            repo: REPO,
            public_key: PUBLIC_KEY,
            current,
            tools: Tools::find(),
            work,
            manifest_time: Duration::from_secs(60),
            installer_time: Duration::from_secs(20 * 60),
        }
    }
}

struct Inner {
    status: UpdateStatus,
    offer: Option<Manifest>,
    checked_at: Option<u64>,
    tried_at: Option<u64>,
    busy: bool,
}

pub struct Updater {
    config: Config,
    host: Box<dyn UpdateHost>,
    inner: Mutex<Inner>,
}

/// One file for curl: where from, where to, how big at most.
struct Want {
    url: String,
    out: PathBuf,
    max: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A tag or file name that can only be read as a value, never as a flag or a path.
fn plain(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>, Code> {
    let file = File::open(path).map_err(|_| Code::NotFound)?;
    let len = file.metadata().map_err(|_| Code::Io)?.len();
    if len > max {
        return Err(Code::BadSignature);
    }
    let mut data = Vec::with_capacity(len as usize);
    file.take(max)
        .read_to_end(&mut data)
        .map_err(|_| Code::Io)?;
    Ok(data)
}

impl Updater {
    pub fn new(config: Config, host: Box<dyn UpdateHost>) -> Updater {
        // Leftovers of an earlier run; an installer still running keeps its own file.
        if let Ok(entries) = fs::read_dir(&config.work) {
            for entry in entries.flatten() {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        Updater {
            config,
            host,
            inner: Mutex::new(Inner {
                status: UpdateStatus::Idle { checked_at: None },
                offer: None,
                checked_at: None,
                tried_at: None,
                busy: false,
            }),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, inner: &mut Inner, status: UpdateStatus) {
        inner.status = status;
        self.host.status(&inner.status);
    }

    pub fn status(&self) -> UpdateStatus {
        self.inner().status.clone()
    }

    /// Looks for a newer signed release. Returns at once with the current status when
    /// a check or an install is already running.
    pub fn check(&self) -> UpdateStatus {
        {
            let mut inner = self.inner();
            if inner.busy {
                return inner.status.clone();
            }
            inner.busy = true;
            inner.tried_at = Some(now_ms());
            let checked_at = inner.checked_at;
            self.set(&mut inner, UpdateStatus::Checking { checked_at });
        }
        let found = self.find();
        let mut inner = self.inner();
        inner.busy = false;
        let status = match found {
            Ok(Some(m)) => {
                inner.checked_at = Some(now_ms());
                let status = UpdateStatus::available(&m);
                inner.offer = Some(m);
                status
            }
            Ok(None) => {
                inner.checked_at = Some(now_ms());
                inner.offer = None;
                UpdateStatus::Current {
                    checked_at: inner.checked_at,
                }
            }
            // A failed check does not take back a release already verified.
            Err(code) => match &inner.offer {
                Some(m) => UpdateStatus::available(m),
                None => UpdateStatus::Error { code },
            },
        };
        self.set(&mut inner, status.clone());
        status
    }

    /// Checks `first` after start and then every 6 hours while `enabled` says so.
    pub fn schedule(
        self: &Arc<Self>,
        first: Duration,
        enabled: impl Fn() -> bool + Send + 'static,
    ) {
        let me = Arc::clone(self);
        let _ = thread::Builder::new()
            .name("update-schedule".into())
            .spawn(move || {
                thread::sleep(first);
                loop {
                    let due = me
                        .inner()
                        .tried_at
                        .is_none_or(|t| now_ms().saturating_sub(t) >= EVERY_MS);
                    if due && enabled() {
                        me.check();
                    }
                    thread::sleep(Duration::from_secs(60));
                }
            });
    }

    /// Downloads, verifies and starts the offered installer in the background.
    pub fn install(self: &Arc<Self>) -> ApiResult<()> {
        let offer = {
            let mut inner = self.inner();
            let offer = match (&inner.status, &inner.offer) {
                (UpdateStatus::Available { .. }, Some(m)) if !inner.busy => m.clone(),
                _ => return Err(ApiError::INVALID),
            };
            inner.busy = true;
            let version = offer.version.to_string();
            self.set(&mut inner, UpdateStatus::Downloading { version });
            offer
        };
        let me = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("update-install".into())
            .spawn(move || me.run_install(offer));
        if spawned.is_err() {
            let mut inner = self.inner();
            inner.busy = false;
            self.set(&mut inner, UpdateStatus::Error { code: Code::Io });
        }
        Ok(())
    }

    fn run_install(&self, offer: Manifest) {
        let version = offer.version.to_string();
        let dir = match self.fresh("install") {
            Ok(dir) => dir,
            Err(code) => return self.finish(UpdateStatus::Error { code }),
        };
        let (path, held) = match self.fetch_installer(&offer, &dir) {
            Ok(got) => got,
            Err(code) => {
                let _ = fs::remove_dir_all(&dir);
                return self.finish(UpdateStatus::Error { code });
            }
        };
        {
            let mut inner = self.inner();
            self.set(&mut inner, UpdateStatus::Installing { version });
        }
        match self.host.launch(&path) {
            Launch::Started => {
                self.host.launched();
                drop(held);
            }
            outcome => {
                drop(held);
                let _ = fs::remove_dir_all(&dir);
                self.finish(match outcome {
                    Launch::Cancelled => UpdateStatus::available(&offer),
                    _ => UpdateStatus::Error { code: Code::Io },
                });
            }
        }
    }

    fn finish(&self, status: UpdateStatus) {
        let mut inner = self.inner();
        inner.busy = false;
        self.set(&mut inner, status);
    }

    fn fresh(&self, kind: &str) -> Result<PathBuf, Code> {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(|_| Code::Io)?;
        let dir = self
            .config
            .work
            .join(format!("{kind}-{}", crate::device::hex(&bytes)));
        fs::create_dir_all(&self.config.work).map_err(|_| Code::Io)?;
        fs::create_dir(&dir).map_err(|_| Code::Io)?;
        Ok(dir)
    }

    fn release_url(&self, tag: Option<&str>) -> String {
        match tag {
            Some(tag) => format!(
                "https://github.com/{}/releases/download/{tag}",
                self.config.repo
            ),
            None => format!(
                "https://github.com/{}/releases/latest/download",
                self.config.repo
            ),
        }
    }

    fn find(&self) -> Result<Option<Manifest>, Code> {
        let dir = self.fresh("check")?;
        let found = self.find_in(&dir);
        let _ = fs::remove_dir_all(&dir);
        found
    }

    fn find_in(&self, dir: &Path) -> Result<Option<Manifest>, Code> {
        let channel = self.config.current.channel();
        let tag = match channel {
            Channel::Stable => None,
            Channel::Testing => Some(TESTING_TAG),
        };
        let base = self.release_url(tag);
        let gh = fetch::gh_args(self.config.repo, tag, &[MANIFEST, SIGNATURE], dir);
        let wants =
            [(MANIFEST, MAX_MANIFEST), (SIGNATURE, MAX_SIGNATURE)].map(|(name, max)| Want {
                url: format!("{base}/{name}"),
                out: dir.join(name),
                max,
            });
        self.download(dir, &gh, &wants, self.config.manifest_time)?;
        let json = read_capped(&dir.join(MANIFEST), MAX_MANIFEST)?;
        let sig = read_capped(&dir.join(SIGNATURE), MAX_SIGNATURE)?;
        let sig = String::from_utf8(sig).map_err(|_| Code::BadSignature)?;
        verify_manifest(
            &json,
            &sig,
            self.config.public_key,
            channel,
            &self.config.current,
        )
        .map_err(|e| ApiError::Core(e).code())
    }

    fn fetch_installer(&self, m: &Manifest, dir: &Path) -> Result<(PathBuf, File), Code> {
        let name = &m.installer.name;
        if !plain(&m.tag) || !plain(name) {
            return Err(Code::Invalid);
        }
        let gh = fetch::gh_args(self.config.repo, Some(&m.tag), &[name], dir);
        let path = dir.join(name);
        let want = Want {
            url: format!("{}/{name}", self.release_url(Some(&m.tag))),
            out: path.clone(),
            max: m.installer.size,
        };
        self.download(dir, &gh, &[want], self.config.installer_time)?;
        let held = install::hold(&path).map_err(|_| Code::NotFound)?;
        verify_installer(&m.installer, &held).map_err(|e| ApiError::Core(e).code())?;
        Ok((path, held))
    }

    /// `gh` first, so private repositories work with the login on this computer;
    /// `curl.exe` when `gh` is missing or cannot help.
    fn download(
        &self,
        dir: &Path,
        gh: &[OsString],
        wants: &[Want],
        limit: Duration,
    ) -> Result<(), Code> {
        let tools = &self.config.tools;
        let mut gh_saw_nothing = false;
        if let Some(program) = &tools.gh {
            match fetch::run(program, gh, dir, &fetch::gh_env(), limit) {
                Ran::Ok => return Ok(()),
                ran => match fetch::classify_gh(&ran) {
                    Failure::Offline => return Err(Code::Offline),
                    Failure::Missing => gh_saw_nothing = true,
                    Failure::Other => {}
                },
            }
        }
        // A logged in `gh` that finds nothing means there is nothing; otherwise the
        // release may simply be private, which only `gh` can read.
        let unseen = if gh_saw_nothing {
            Code::NotFound
        } else {
            Code::NoGh
        };
        let Some(curl) = &tools.curl else {
            return Err(unseen);
        };
        for want in wants {
            let args = fetch::curl_args(&want.url, &want.out, want.max, limit.as_secs().max(1));
            match fetch::run(curl, &args, dir, &[], limit + Duration::from_secs(5)) {
                Ran::Ok => {}
                ran => {
                    return Err(match fetch::classify_curl(&ran) {
                        Failure::Missing => unseen,
                        Failure::Offline | Failure::Other => Code::Offline,
                    })
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_matches_the_contract() {
        let s = |v: UpdateStatus| serde_json::to_value(v).unwrap();
        assert_eq!(
            s(UpdateStatus::Idle { checked_at: None }),
            json!({"state": "idle", "checkedAt": null})
        );
        assert_eq!(
            s(UpdateStatus::Current {
                checked_at: Some(5)
            }),
            json!({"state": "current", "checkedAt": 5})
        );
        assert_eq!(
            s(UpdateStatus::Available {
                version: "1.2.0".into(),
                notes: "n".into()
            }),
            json!({"state": "available", "version": "1.2.0", "notes": "n"})
        );
        assert_eq!(
            s(UpdateStatus::Installing {
                version: "1".into()
            }),
            json!({"state": "installing", "version": "1"})
        );
        assert_eq!(
            s(UpdateStatus::Error { code: Code::NoGh }),
            json!({"state": "error", "code": "no_gh"})
        );
    }

    /// The value in the `docs/IDS.md` row that starts with `what`.
    fn id(what: &str) -> String {
        let ids = include_str!("../../../../docs/IDS.md");
        let row = ids
            .lines()
            .find(|l| l.starts_with(&format!("| {what} |")))
            .unwrap_or_else(|| panic!("no {what} row"));
        row.split('`').nth(1).unwrap().to_owned()
    }

    #[test]
    fn compiled_identities_match_the_ids_document() {
        assert_eq!(PUBLIC_KEY, id("Update public key (minisign)"));
        assert_eq!(REPO, id("Repository"));
        assert_eq!(
            Config::new("1.0.0".parse().unwrap(), PathBuf::from(r"C:\x")).public_key,
            PUBLIC_KEY
        );
    }

    #[test]
    fn only_plain_names_reach_the_command_line() {
        assert!(plain("v1.2.0-testing.3"));
        assert!(plain("Obskure_1.2.0_x64-setup.exe"));
        for bad in [
            "",
            "-x",
            "--repo=evil",
            ".hidden",
            "a/b",
            r"a\b",
            "a b",
            "..",
            "a\"b",
        ] {
            assert!(!plain(bad), "{bad}");
        }
        assert!(!plain(&"a".repeat(129)));
    }
}
