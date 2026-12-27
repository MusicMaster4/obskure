//! Work on the open vault: items, secrets, the clipboard, import and export, settings
//! and paired browsers.

use super::{Effects, Phase, Session, Stage};
use crate::error::{ApiError, ApiResult};
use obskure_core::{
    CopyField, Error as CoreError, GeneratedEntry, Health, HistoryEntry, ImportPreview, ItemInput,
    ItemSummary, Otp, PairingKey, PairingSummary, RevealField, SettingsPatch, VaultSettings,
};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// How long a confirmed code may be spent on loosening `codeForSecrets`.
const CODE_GRANT_MS: u64 = 60_000;

/// How long a copied value stays when the vault is not open to say otherwise.
const DEFAULT_CLIPBOARD_SECONDS: u32 = 30;

impl Session {
    pub fn list_items(&self) -> ApiResult<Vec<ItemSummary>> {
        self.with_vault(|v, _| Ok(v.items()))
    }

    pub fn reveal(&self, id: &str, field: RevealField) -> ApiResult<Zeroizing<String>> {
        self.with_vault(|v, _| v.reveal(id, field).map_err(Into::into))
    }

    pub fn reveal_history(&self, id: &str) -> ApiResult<Vec<HistoryEntry>> {
        self.with_vault(|v, _| v.reveal_history(id).map_err(Into::into))
    }

    pub fn otp(&self, id: &str) -> ApiResult<Otp> {
        self.with_vault(|v, _| v.otp(id).map_err(Into::into))
    }

    /// Puts a field on the clipboard. Returns how long it stays, 0 for until replaced.
    pub fn copy(&self, id: &str, field: CopyField) -> ApiResult<u32> {
        self.with_vault(|v, _| {
            let value = v.copy_value(id, field)?;
            let seconds = v.settings().clipboard_seconds;
            self.clipboard.copy_secret(&value, seconds)?;
            Ok(seconds)
        })
    }

    /// Copies a value the UI already shows: a generated password, the recovery key
    /// during onboarding. Same clearing rules. With the vault open it is also kept in
    /// the recent passwords, unless it is the vault's own recovery key.
    pub fn copy_text(&self, value: &str) -> ApiResult<()> {
        if value.is_empty() || value.len() > 4096 {
            return Err(ApiError::INVALID);
        }
        if matches!(self.ready().stage, Stage::Onboarding) {
            self.clipboard
                .copy_secret(value, DEFAULT_CLIPBOARD_SECONDS)?;
            return Ok(());
        }
        self.with_vault(|v, _| {
            v.remember_generated(None, value)?;
            self.clipboard
                .copy_secret(value, v.settings().clipboard_seconds)?;
            Ok(())
        })
    }

    /// Recent passwords, newest first.
    pub fn list_generated(&self) -> ApiResult<Vec<GeneratedEntry>> {
        self.with_vault(|v, _| Ok(v.generated()))
    }

    pub fn reveal_generated(&self, id: &str) -> ApiResult<Zeroizing<String>> {
        self.with_vault(|v, _| v.reveal_generated(id).map_err(Into::into))
    }

    /// Puts a recent password on the clipboard, under the same rule as `reveal`.
    pub fn copy_generated(&self, id: &str) -> ApiResult<u32> {
        self.with_vault(|v, _| {
            let value = v.reveal_generated(id)?;
            let seconds = v.settings().clipboard_seconds;
            self.clipboard.copy_secret(&value, seconds)?;
            Ok(seconds)
        })
    }

    pub fn clear_generated(&self) -> ApiResult<()> {
        self.with_vault(|v, _| v.clear_generated().map_err(Into::into))
    }

    pub fn save_item(&self, item: ItemInput) -> ApiResult<ItemSummary> {
        let saved = self.with_vault(|v, _| v.save_item(item).map_err(Into::into))?;
        self.emit(Effects::ITEMS);
        Ok(saved)
    }

    pub fn delete_item(&self, id: &str) -> ApiResult<()> {
        self.with_vault(|v, _| v.delete_item(id).map_err(Into::into))?;
        self.emit(Effects::ITEMS);
        Ok(())
    }

    pub fn restore_item(&self, id: &str) -> ApiResult<()> {
        self.with_vault(|v, _| v.restore_item(id).map_err(Into::into))?;
        self.emit(Effects::ITEMS);
        Ok(())
    }

    pub fn purge_item(&self, id: &str) -> ApiResult<()> {
        self.with_vault(|v, _| v.purge_item(id).map_err(Into::into))?;
        self.emit(Effects::ITEMS);
        Ok(())
    }

    /// The first address of a live item, to open in the browser.
    pub fn item_url(&self, id: &str) -> ApiResult<String> {
        self.with_vault(|v, _| {
            let item = v.item(id)?;
            if item.deleted_at.is_some() {
                return Err(ApiError::NOT_FOUND);
            }
            item.urls.into_iter().next().ok_or(ApiError::NOT_FOUND)
        })
    }

    pub fn health(&self) -> ApiResult<Health> {
        self.with_vault(|v, _| Ok(v.health()))
    }

    /// Reads a CSV export and keeps the plan for `import_commit`.
    pub fn import_prepare(&self, csv: &[u8], file: PathBuf) -> ApiResult<ImportPreview> {
        self.with_vault(|v, import| {
            let plan = v.import_prepare(csv)?;
            let preview = plan.preview(&file.to_string_lossy());
            *import = Some((plan, file));
            Ok(preview)
        })
    }

    /// Adds the planned rows. Returns how many, and the file they came from.
    pub fn import_commit(&self) -> ApiResult<(usize, PathBuf)> {
        let done = self.with_vault(|v, import| {
            let (plan, file) = import.take().ok_or(ApiError::EXPIRED)?;
            Ok((v.import_commit(plan)?, file))
        })?;
        self.emit(Effects::ITEMS);
        Ok(done)
    }

    pub fn export_copy(&self, dest: &Path) -> ApiResult<()> {
        self.with_vault(|v, _| v.export_copy(dest).map_err(Into::into))
    }

    pub fn vault_settings(&self) -> ApiResult<VaultSettings> {
        self.with_vault(|v, _| Ok(v.settings()))
    }

    /// Applies the vault's settings. The app applies the other two.
    ///
    /// Loosening `codeForSecrets` would let secrets out without the code it asks for,
    /// so it needs a code confirmed within the last minute, spent by the change.
    pub fn set_vault_settings(&self, patch: &SettingsPatch) -> ApiResult<VaultSettings> {
        let next = self.with_vault(|v, _| {
            let now = v.settings().code_for_secrets;
            let loosens = patch
                .code_for_secrets
                .is_some_and(|next| next.strictness() < now.strictness());
            if loosens && !self.spend_code_grant() {
                return Err(CoreError::CodeRequired.into());
            }
            v.set_settings(patch).map_err(Into::into)
        })?;
        if patch.clipboard_seconds == Some(0) {
            self.clipboard.keep();
        }
        // A connected extension reads `autofill` from `status`, which it asks again after
        // an items push.
        self.emit(Effects {
            state: true,
            items: patch.autofill.is_some(),
            ..Effects::default()
        });
        Ok(next)
    }

    pub(crate) fn grant_code(&self) {
        let now = self.env.now();
        *self.code_grant.lock().unwrap_or_else(|p| p.into_inner()) = Some(now);
    }

    fn spend_code_grant(&self) -> bool {
        let now = self.env.now();
        self.code_grant
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
            .is_some_and(|at| now.saturating_sub(at) <= CODE_GRANT_MS)
    }

    pub fn pairings(&self) -> Vec<PairingSummary> {
        if !self.is_unlocked() {
            return Vec::new();
        }
        self.with_vault(|v, _| Ok(v.pairings())).unwrap_or_default()
    }

    pub fn pairing_key(&self, id: &str) -> Option<PairingKey> {
        if !self.is_unlocked() {
            return None;
        }
        self.with_vault(|v, _| Ok(v.pairing_key(id).ok()))
            .ok()
            .flatten()
    }

    pub fn add_pairing(&self, id: &str, name: &str, key: &PairingKey) -> ApiResult<()> {
        self.with_vault(|v, _| v.add_pairing(id, name, key).map_err(Into::into))
    }

    pub fn touch_pairing(&self, id: &str) {
        let _ = self.with_vault(|v, _| v.touch_pairing(id).map_err(Into::into));
    }

    pub fn forget_pairing(&self, id: &str) -> ApiResult<()> {
        self.with_vault(|v, _| v.forget_pairing(id).map_err(Into::into))
    }

    /// The phase, for code that must not wait.
    pub fn phase_now(&self) -> Phase {
        self.inner().stage.phase()
    }
}
