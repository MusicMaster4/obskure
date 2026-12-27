//! Settings. Those that matter for security live in the encrypted payload;
//! `launchAtLogin` and `autoUpdate` live in the app's `settings.json`.

use crate::email::is_email;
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

impl CodePolicy {
    /// Higher asks for the code more often.
    pub fn strictness(self) -> u8 {
        match self {
            CodePolicy::UnlockOnly => 0,
            CodePolicy::FiveMinutes => 1,
            CodePolicy::Always => 2,
        }
    }
}

/// The part of `Settings` kept in the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultSettings {
    /// Minutes without input. 1 to 240.
    pub auto_lock_minutes: u32,
    pub code_for_secrets: CodePolicy,
    /// 10 to 120, or 0 to never clear it.
    pub clipboard_seconds: u32,
    /// Fill on page load, exact address only.
    pub autofill: bool,
    /// Save new logins from the browser without asking.
    pub auto_save: bool,
    /// Offered when signing up somewhere. "" when not set.
    pub default_email: String,
}

impl Default for VaultSettings {
    fn default() -> Self {
        VaultSettings {
            auto_lock_minutes: 10,
            code_for_secrets: CodePolicy::FiveMinutes,
            clipboard_seconds: 30,
            autofill: true,
            auto_save: true,
            default_email: String::new(),
        }
    }
}

const AUTO_LOCK: std::ops::RangeInclusive<u32> = 1..=240;
const CLIPBOARD: std::ops::RangeInclusive<u32> = 10..=120;

/// "" or an address, trimmed.
fn default_email(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || is_email(value) {
        Ok(value.to_owned())
    } else {
        Err(Error::Invalid("defaultEmail"))
    }
}

impl VaultSettings {
    pub(crate) fn apply(&self, patch: &SettingsPatch) -> Result<VaultSettings> {
        let mut next = self.clone();
        if let Some(m) = patch.auto_lock_minutes {
            if !AUTO_LOCK.contains(&m) {
                return Err(Error::Invalid("autoLockMinutes"));
            }
            next.auto_lock_minutes = m;
        }
        if let Some(s) = patch.clipboard_seconds {
            if s != 0 && !CLIPBOARD.contains(&s) {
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
        if let Some(a) = patch.auto_save {
            next.auto_save = a;
        }
        if let Some(e) = &patch.default_email {
            next.default_email = default_email(e)?;
        }
        Ok(next)
    }

    /// Values from the payload are ours, but a bad one must not lock anyone out.
    pub(crate) fn clamped(mut self) -> Self {
        self.auto_lock_minutes = self
            .auto_lock_minutes
            .clamp(*AUTO_LOCK.start(), *AUTO_LOCK.end());
        if self.clipboard_seconds != 0 {
            self.clipboard_seconds = self
                .clipboard_seconds
                .clamp(*CLIPBOARD.start(), *CLIPBOARD.end());
        }
        self.default_email = default_email(&self.default_email).unwrap_or_default();
        self
    }
}

/// The `Settings` of `app/src/lib/api.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(flatten)]
    pub vault: VaultSettings,
    pub launch_at_login: bool,
    pub auto_update: bool,
}

/// `Partial<Settings>`. The vault applies its fields; the app applies the other two.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    pub auto_lock_minutes: Option<u32>,
    pub code_for_secrets: Option<CodePolicy>,
    pub clipboard_seconds: Option<u32>,
    pub autofill: Option<bool>,
    pub auto_save: Option<bool>,
    pub default_email: Option<String>,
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
            r#"{"autoLockMinutes":10,"codeForSecrets":"five_minutes","clipboardSeconds":30,"autofill":true,"autoSave":true,"defaultEmail":"","launchAtLogin":true,"autoUpdate":false}"#
        );
        let patch: SettingsPatch = serde_json::from_str(
            r#"{"codeForSecrets":"unlock_only","autoUpdate":true,"autoSave":false,"defaultEmail":"a@b.c"}"#,
        )
        .unwrap();
        assert_eq!(patch.code_for_secrets, Some(CodePolicy::UnlockOnly));
        assert_eq!(patch.auto_update, Some(true));
        assert_eq!(patch.auto_save, Some(false));
        assert_eq!(patch.default_email.as_deref(), Some("a@b.c"));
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
                autofill: Some(false),
                auto_save: Some(false),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            (
                ok.auto_lock_minutes,
                ok.clipboard_seconds,
                ok.autofill,
                ok.auto_save
            ),
            (240, 10, false, false)
        );
        let never = base
            .apply(&SettingsPatch {
                clipboard_seconds: Some(0),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(never.clipboard_seconds, 0);
        assert_eq!(never.clamped().clipboard_seconds, 0, "survives a reload");
        let wild = VaultSettings {
            auto_lock_minutes: 0,
            clipboard_seconds: 999,
            default_email: "not an address".into(),
            ..base
        }
        .clamped();
        assert_eq!((wild.auto_lock_minutes, wild.clipboard_seconds), (1, 120));
        assert_eq!(wild.default_email, "");
    }

    #[test]
    fn default_email_is_empty_or_an_address() {
        let base = VaultSettings::default();
        let set = |e: &str| {
            base.apply(&SettingsPatch {
                default_email: Some(e.into()),
                ..Default::default()
            })
            .map(|s| s.default_email)
        };
        assert_eq!(set("  ana@example.com ").unwrap(), "ana@example.com");
        assert_eq!(set("").unwrap(), "");
        assert_eq!(set("   ").unwrap(), "");
        for bad in [
            "ana",
            "ana@",
            "a b@c.d",
            &format!("{}@b.c", "a".repeat(260)),
        ] {
            assert_eq!(set(bad), Err(Error::Invalid("defaultEmail")), "{bad}");
        }
    }

    #[test]
    fn strictness_orders_policies() {
        assert!(CodePolicy::UnlockOnly.strictness() < CodePolicy::FiveMinutes.strictness());
        assert!(CodePolicy::FiveMinutes.strictness() < CodePolicy::Always.strictness());
    }
}
