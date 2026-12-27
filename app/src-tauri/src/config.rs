//! `settings.json`: the two settings needed while the vault is locked. Nothing in it
//! is sensitive; everything security relevant lives in the vault.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub launch_at_login: bool,
    pub auto_update: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            launch_at_login: false,
            auto_update: true,
        }
    }
}

const MAX_BYTES: u64 = 64 * 1024;

impl AppSettings {
    /// Missing, oversized or unreadable files give the defaults.
    pub fn load(path: &Path) -> AppSettings {
        let read = || -> Option<AppSettings> {
            if fs::metadata(path).ok()?.len() > MAX_BYTES {
                return None;
            }
            serde_json::from_slice(&fs::read(path).ok()?).ok()
        };
        read().unwrap_or_default()
    }

    /// Writes a temp file beside the target, then renames it over.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let dir = path
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?;
        fs::create_dir_all(dir)?;
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&body)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("obskure-app-config-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        assert_eq!(AppSettings::load(&path), AppSettings::default());
        assert!(!AppSettings::default().launch_at_login, "off by default");

        let s = AppSettings {
            launch_at_login: true,
            auto_update: false,
        };
        s.save(&path).unwrap();
        assert_eq!(AppSettings::load(&path), s);
        assert_eq!(
            fs::read_to_string(&path)
                .unwrap()
                .replace([' ', '\n', '\r'], ""),
            r#"{"launchAtLogin":true,"autoUpdate":false}"#
        );

        fs::write(&path, b"{not json").unwrap();
        assert_eq!(AppSettings::load(&path), AppSettings::default());
        fs::write(&path, br#"{"autoUpdate":false}"#).unwrap();
        assert!(!AppSettings::load(&path).auto_update);
        fs::write(&path, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert_eq!(AppSettings::load(&path), AppSettings::default());
        fs::remove_dir_all(&dir).unwrap();
    }
}
