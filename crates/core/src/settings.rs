//! Settings. The four that matter for security live in the encrypted payload;
//! `launchAtLogin` and `autoUpdate` live in the app's `settings.json`.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};

/// When a reveal or copy asks for the authenticator code again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodePolicy {
    Always,
    FiveMinutes,
    UnlockOnly,
}

/// The part of `Settings` kept in the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultSettings {
    /// Minutes without input. 1 to 240.
    pub auto_lock_minutes: u32,
    pub code_for_secrets: CodePolicy,
    /// 10 to 120.
    pub clipboard_seconds: u32,
    /// Fill on page load, exact address only.
    pub autofill: bool,
}

impl Default for VaultSettings {
    fn default() -> Self {
        VaultSettings {
            auto_lock_minutes: 10,
            code_for_secrets: CodePolicy::FiveMinutes,
            clipboard_seconds: 30,
            autofill: false,
        }
    }
}

const AUTO_LOCK: std::ops::RangeInclusive<u32> = 1..=240;
const CLIPBOARD: std::ops::RangeInclusive<u32> = 10..=120;

impl VaultSettings {
    pub(crate) fn apply(&self, patch: &SettingsPatch) -> Result<VaultSettings> {
        let mut next = *self;
        if let Some(m) = patch.auto_lock_minutes {
            if !AUTO_LOCK.contains(&m) {
                return Err(Error::Invalid("autoLockMinutes"));
            }
            next.auto_lock_minutes = m;
        }
        if let Some(s) = patch.clipboard_seconds {
            if !CLIPBOARD.contains(&s) {
                return Err(Error::Invalid("clipboardSeconds"));
            }
            next.clipboard_seconds = s;
        }
        if let Some(p) = patch.code_for_secrets {
            next.code_for_secrets = p;
        }
        if let Some(a) = patch.autofill {
            next.autofill = a;
        }
        Ok(next)
    }

    /// Values from the payload are ours, but a bad one must not lock anyone out.
    pub(crate) fn clamped(mut self) -> Self {
        self.auto_lock_minutes = self
            .auto_lock_minutes
            .clamp(*AUTO_LOCK.start(), *AUTO_LOCK.end());
        self.clipboard_seconds = self
            .clipboard_seconds
            .clamp(*CLIPBOARD.start(), *CLIPBOARD.end());
        self
    }
}

/// The `Settings` of `app/src/lib/api.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(flatten)]
    pub vault: VaultSettings,
    pub launch_at_login: bool,
    pub auto_update: bool,
}

/// `Partial<Settings>`. The vault applies its four fields; the app applies the other two.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    pub auto_lock_minutes: Option<u32>,
    pub code_for_secrets: Option<CodePolicy>,
    pub clipboard_seconds: Option<u32>,
    pub autofill: Option<bool>,
    pub launch_at_login: Option<bool>,
    pub auto_update: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_match_api() {
        let s = Settings {
            vault: VaultSettings::default(),
            launch_at_login: true,
            auto_update: false,
        };
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"{"autoLockMinutes":10,"codeForSecrets":"five_minutes","clipboardSeconds":30,"autofill":false,"launchAtLogin":true,"autoUpdate":false}"#
        );
        let patch: SettingsPatch =
            serde_json::from_str(r#"{"codeForSecrets":"unlock_only","autoUpdate":true}"#).unwrap();
        assert_eq!(patch.code_for_secrets, Some(CodePolicy::UnlockOnly));
        assert_eq!(patch.auto_update, Some(true));
        assert!(serde_json::from_str::<SettingsPatch>(r#"{"bogus":1}"#).is_err());
    }

    #[test]
    fn ranges_enforced() {
        let base = VaultSettings::default();
        let bad = |p: SettingsPatch| base.apply(&p).is_err();
        assert!(bad(SettingsPatch {
            auto_lock_minutes: Some(0),
            ..Default::default()
        }));
        assert!(bad(SettingsPatch {
            auto_lock_minutes: Some(241),
            ..Default::default()
        }));
        assert!(bad(SettingsPatch {
            clipboard_seconds: Some(9),
            ..Default::default()
        }));
        assert!(bad(SettingsPatch {
            clipboard_seconds: Some(121),
            ..Default::default()
        }));
        let ok = base
            .apply(&SettingsPatch {
                auto_lock_minutes: Some(240),
                clipboard_seconds: Some(10),
                autofill: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            (ok.auto_lock_minutes, ok.clipboard_seconds, ok.autofill),
            (240, 10, true)
        );
        let wild = VaultSettings {
            auto_lock_minutes: 0,
            clipboard_seconds: 999,
            ..base
        }
        .clamped();
        assert_eq!((wild.auto_lock_minutes, wild.clipboard_seconds), (1, 120));
    }
}
