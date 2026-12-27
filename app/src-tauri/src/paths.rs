//! Where things live, and the names that keep a debug build away from the real vault.
//!
//! Release: `%APPDATA%\Obskure` for the vault and settings, `%LOCALAPPDATA%\Obskure` for
//! the WebView profile and downloads. Debug: `OBSKURE_DATA_DIR` (absolute) or
//! `Obskure Dev`, a TPM key and a single-instance name of their own, so tests can run
//! next to an installed app. Release builds never read `OBSKURE_*`.

use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

pub const VAULT_FILE: &str = "vault.obsk";
pub const SETTINGS_FILE: &str = "settings.json";
const RELEASE_ID: &str = "dev.obskure.app";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub vault: PathBuf,
    pub settings: PathBuf,
    /// WebView2 user data folder.
    pub webview: PathBuf,
    /// Update downloads.
    pub updates: PathBuf,
    /// Name of the TPM key that seals the device secret.
    pub device_key: String,
    /// Single-instance identifier.
    pub instance: String,
}

/// Debug-only overrides, read once at startup. Release builds never read them.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    pub data_dir: Option<OsString>,
    /// `OBSKURE_PIPE`: the pipe to serve, as the debug host accepts it.
    pub pipe: Option<String>,
    /// `OBSKURE_CDP_PORT`: lets tests drive the WebView over the DevTools protocol.
    pub cdp_port: Option<u16>,
    /// `OBSKURE_TEST_DIR`: dialogs, the clipboard and the shell talk to files here.
    pub test_dir: Option<PathBuf>,
    /// `OBSKURE_WINDOW=offscreen`: the window opens out of sight, unfocused, without a
    /// taskbar button or tray icon.
    pub offscreen: bool,
}

impl Overrides {
    pub fn from_env(debug: bool) -> Self {
        if !debug {
            return Overrides::default();
        }
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Overrides {
            data_dir: std::env::var_os("OBSKURE_DATA_DIR").filter(|v| !v.is_empty()),
            pipe: var("OBSKURE_PIPE").filter(|p| p.starts_with(r"\\.\pipe\")),
            cdp_port: var("OBSKURE_CDP_PORT").and_then(|p| p.parse().ok()),
            test_dir: var("OBSKURE_TEST_DIR")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
            offscreen: var("OBSKURE_WINDOW").as_deref() == Some("offscreen"),
        }
    }
}

impl Paths {
    pub fn resolve(debug: bool, overrides: &Overrides) -> io::Result<Paths> {
        let roaming = dirs::config_dir().ok_or_else(|| missing("APPDATA"))?;
        let local = dirs::data_local_dir().ok_or_else(|| missing("LOCALAPPDATA"))?;
        Self::build(debug, overrides, &roaming, &local)
    }

    fn build(
        debug: bool,
        overrides: &Overrides,
        roaming: &Path,
        local: &Path,
    ) -> io::Result<Paths> {
        let (data_dir, local_dir, device_key, instance) = match (debug, &overrides.data_dir) {
            (false, _) => (
                roaming.join("Obskure"),
                local.join("Obskure"),
                "Obskure Device".to_owned(),
                RELEASE_ID.to_owned(),
            ),
            (true, None) => (
                roaming.join("Obskure Dev"),
                local.join("Obskure Dev"),
                "Obskure Dev Device".to_owned(),
                format!("{RELEASE_ID}.dev"),
            ),
            (true, Some(dir)) => {
                let dir = PathBuf::from(dir);
                if !dir.is_absolute() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "OBSKURE_DATA_DIR must be absolute",
                    ));
                }
                let tag = short_hash(&dir.to_string_lossy());
                (
                    dir.clone(),
                    dir.join("local"),
                    format!("Obskure Dev Device {tag}"),
                    format!("{RELEASE_ID}.dev.{tag}"),
                )
            }
        };
        Ok(Paths {
            vault: data_dir.join(VAULT_FILE),
            settings: data_dir.join(SETTINGS_FILE),
            webview: local_dir.join("WebView2"),
            updates: local_dir.join("updates"),
            data_dir,
            device_key,
            instance,
        })
    }
}

/// First 16 hex characters of SHA-256, to give each test folder its own names.
pub fn short_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn missing(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{what} is not set"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(debug: bool, dir: Option<&str>) -> io::Result<Paths> {
        let overrides = Overrides {
            data_dir: dir.map(OsString::from),
            ..Overrides::default()
        };
        Paths::build(debug, &overrides, Path::new(r"C:\R"), Path::new(r"C:\L"))
    }

    #[test]
    fn release_reads_no_variables() {
        std::env::set_var("OBSKURE_CDP_PORT", "9222");
        std::env::set_var("OBSKURE_WINDOW", "offscreen");
        let release = Overrides::from_env(false);
        let debug = Overrides::from_env(true);
        std::env::remove_var("OBSKURE_CDP_PORT");
        std::env::remove_var("OBSKURE_WINDOW");
        assert!(release.cdp_port.is_none() && !release.offscreen && release.data_dir.is_none());
        assert_eq!(debug.cdp_port, Some(9222));
        assert!(debug.offscreen);
    }

    #[test]
    fn release_ignores_overrides() {
        let p = build(false, Some(r"C:\elsewhere")).unwrap();
        assert_eq!(p.vault, Path::new(r"C:\R\Obskure\vault.obsk"));
        assert_eq!(p.settings, Path::new(r"C:\R\Obskure\settings.json"));
        assert_eq!(p.webview, Path::new(r"C:\L\Obskure\WebView2"));
        assert_eq!(p.device_key, "Obskure Device");
        assert_eq!(p.instance, "dev.obskure.app");
    }

    #[test]
    fn debug_never_shares_names_with_release() {
        let p = build(true, None).unwrap();
        assert_eq!(p.vault, Path::new(r"C:\R\Obskure Dev\vault.obsk"));
        assert_eq!(p.device_key, "Obskure Dev Device");
        assert_ne!(p.instance, "dev.obskure.app");

        let t = build(true, Some(r"C:\tmp\a")).unwrap();
        assert_eq!(t.vault, Path::new(r"C:\tmp\a\vault.obsk"));
        assert_eq!(t.webview, Path::new(r"C:\tmp\a\local\WebView2"));
        let tag = short_hash(r"C:\tmp\a");
        assert_eq!(t.device_key, format!("Obskure Dev Device {tag}"));
        assert_eq!(t.instance, format!("dev.obskure.app.dev.{tag}"));
        assert_ne!(
            build(true, Some(r"C:\tmp\b")).unwrap().device_key,
            t.device_key
        );
        assert!(build(true, Some("relative")).is_err());
    }
}
