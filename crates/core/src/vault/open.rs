use super::{Core, LockedVault};
use crate::clock::MINUTE;
use crate::crypto::random_array;
use crate::device::Provider;
use crate::error::{Error, Result};
use crate::format;
use crate::health::{self, Health};
use crate::items::{self, Entry, HistoryEntry, ItemInput, ItemSummary};
use crate::kdf::KdfParams;
use crate::sealed::Field;
use crate::settings::{CodePolicy, SettingsPatch, VaultSettings};
use crate::store;
use crate::totp::{Enrollment, Otp, Totp};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;
use zeroize::Zeroizing;

const CODE_TRIES: u8 = 5;
const RECENT_CODE: u64 = 5 * MINUTE;

/// A field `reveal` can return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RevealField {
    Password,
    Notes,
    Otp,
}

/// The `CopyField` of `app/src/lib/api.ts`. `Otp` copies the current code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CopyField {
    Username,
    Password,
    Otp,
    Notes,
}

/// The open vault. The only state that can read or change items.
pub struct Vault {
    pub(super) core: Core,
    code_at: Option<u64>,
    grant: bool,
    wrong: u8,
    spent: bool,
    pub(super) enrolling: Option<Enrollment>,
    /// When the browser saved without asking, for the limit on how often it may.
    pub(super) auto_saves: Vec<u64>,
}

impl Vault {
    pub(super) fn new(core: Core, code_at: u64) -> Self {
        Vault {
            core,
            code_at: Some(code_at),
            grant: false,
            wrong: 0,
            spent: false,
            enrolling: None,
            auto_saves: Vec::new(),
        }
    }

    pub(super) fn resumed(core: Core) -> Self {
        let mut vault = Self::new(core, 0);
        vault.code_at = None;
        vault
    }

    pub fn path(&self) -> &Path {
        &self.core.path
    }

    pub fn sealed_by(&self) -> Provider {
        self.core.header.device_slot().provider
    }

    pub fn kdf(&self) -> KdfParams {
        self.core.header.kdf.params()
    }

    pub fn lock(self) -> LockedVault {
        self.core.lock()
    }

    /// The last save did not reach the disk (full, read-only or held open). Changes that
    /// must not be lost are kept in memory until a save works.
    pub fn save_failed(&self) -> bool {
        self.core.save_failed
    }

    /// Refuses everything after too many wrong codes: the app must lock.
    pub(super) fn usable(&self) -> Result<()> {
        if self.spent {
            Err(Error::Locked)
        } else {
            Ok(())
        }
    }

    /// Whether `codeForSecrets` lets a secret out now. `Always` lets exactly
    /// one out per confirmed code.
    pub(super) fn authorize(&mut self) -> Result<()> {
        self.usable()?;
        let now = self.core.env.now();
        match self.core.contents.settings.code_for_secrets {
            CodePolicy::UnlockOnly => Ok(()),
            CodePolicy::FiveMinutes
                if self
                    .code_at
                    .is_some_and(|at| (at..=at.saturating_add(RECENT_CODE)).contains(&now)) =>
            {
                Ok(())
            }
            CodePolicy::Always if self.grant => {
                self.grant = false;
                Ok(())
            }
            _ => Err(Error::CodeRequired),
        }
    }

    /// Checks an authenticator code and spends its step, under the same throttle as
    /// passwords. Five wrong in a row and the vault refuses everything until it is locked.
    /// A disk that refuses the step does not refuse the code: the step stays in memory.
    pub(super) fn check_code(&mut self, code: &str) -> Result<()> {
        self.usable()?;
        let now = self.core.env.now();
        let authenticator = self.core.contents.authenticator(&self.core.session)?;
        let env = self.core.env.clone();
        let after = self.core.contents.last_step.max(env.spent_step());
        let checked = env.attempt_code(|| {
            authenticator
                .verify(code, after, now)
                .ok_or(Error::WrongCode { left: None })
        });
        match checked {
            Ok(step) => {
                env.spend_step(step);
                self.core.commit_or_keep(|c, _, _| {
                    c.last_step = step;
                    Ok(())
                })?;
                self.wrong = 0;
                Ok(())
            }
            Err(Error::WrongCode { .. }) => {
                self.wrong += 1;
                let left = CODE_TRIES.saturating_sub(self.wrong);
                if left == 0 {
                    self.spent = true;
                }
                Err(Error::WrongCode { left: Some(left) })
            }
            Err(e) => Err(e),
        }
    }

    /// `confirmCode`: after `code_required`, before trying the reveal or copy again.
    pub fn confirm_code(&mut self, code: &str) -> Result<()> {
        self.check_code(code)?;
        self.code_at = Some(self.core.env.now());
        self.grant = true;
        Ok(())
    }

    /// The master password, checked against the device slot. Throttled.
    pub(super) fn check_password(&self, password: &str) -> Result<()> {
        let env = &self.core.env;
        env.attempt(|| super::slots::open_device_slot(env, &self.core.header, password))
            .map(drop)
    }

    pub(super) fn entry(&self, id: &str) -> Result<&Entry> {
        self.core
            .contents
            .items
            .iter()
            .find(|e| e.id == id)
            .ok_or(Error::NotFound)
    }

    fn entry_mut<'a>(items: &'a mut [Entry], id: &str) -> Result<&'a mut Entry> {
        items.iter_mut().find(|e| e.id == id).ok_or(Error::NotFound)
    }

    fn reused_ids(&self) -> HashSet<String> {
        health::reused_groups(&self.core.contents.items)
            .into_iter()
            .flatten()
            .collect()
    }

    /// Every item, deleted ones included. Favorites first, then by title.
    pub fn items(&self) -> Vec<ItemSummary> {
        let reused = self.reused_ids();
        let mut out: Vec<ItemSummary> = self
            .core
            .contents
            .items
            .iter()
            .map(|e| e.summary(reused.contains(&e.id)))
            .collect();
        out.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn item(&self, id: &str) -> Result<ItemSummary> {
        let reused = self.reused_ids();
        self.entry(id).map(|e| e.summary(reused.contains(&e.id)))
    }

    /// Live items.
    pub fn count(&self) -> usize {
        self.core.contents.items.iter().filter(|e| e.live()).count()
    }

    /// One secret, if `codeForSecrets` allows it now. A missing item or field
    /// is reported before the policy, so it never spends a confirmed code.
    pub fn reveal(&mut self, id: &str, field: RevealField) -> Result<Zeroizing<String>> {
        let pick = |e: &Entry| match field {
            RevealField::Password => (Field::Password, e.password.clone()),
            RevealField::Notes => (Field::Notes, e.notes.clone()),
            RevealField::Otp => (Field::Otp, e.otp.clone()),
        };
        let (kind, sealed) = pick(self.entry(id)?);
        let sealed = sealed.ok_or(Error::NotFound)?;
        self.authorize()?;
        self.core.session.open_str(kind, id, &sealed)
    }

    pub fn reveal_history(&mut self, id: &str) -> Result<Vec<HistoryEntry>> {
        self.entry(id)?;
        self.authorize()?;
        self.entry(id)?.reveal_history(&self.core.session)
    }

    /// The value to put on the clipboard. Usernames and current codes are not
    /// secrets; passwords and notes follow `codeForSecrets`.
    pub fn copy_value(&mut self, id: &str, field: CopyField) -> Result<Zeroizing<String>> {
        self.usable()?;
        match field {
            CopyField::Username => Ok(Zeroizing::new(self.entry(id)?.username.clone())),
            CopyField::Otp => Ok(Zeroizing::new(self.otp(id)?.code)),
            CopyField::Password => self.reveal(id, RevealField::Password),
            CopyField::Notes => self.reveal(id, RevealField::Notes),
        }
    }

    /// The current one-time code of an item.
    pub fn otp(&self, id: &str) -> Result<Otp> {
        self.usable()?;
        let e = self.entry(id)?;
        let sealed = e.otp.as_ref().ok_or(Error::NotFound)?;
        let text = self.core.session.open_str(Field::Otp, &e.id, sealed)?;
        Ok(Totp::parse(&text)?.otp(self.core.env.now()))
    }

    /// Creates or updates an item and saves the vault.
    pub fn save_item(&mut self, input: ItemInput) -> Result<ItemSummary> {
        self.usable()?;
        let id = input.id.clone();
        let clean = items::clean(input)?;
        let id = self.core.commit(|c, session, now| {
            let entry = match id {
                Some(id) => Self::entry_mut(&mut c.items, &id)?,
                None => {
                    let id = new_id()?;
                    c.items.push(Entry::new(id, clean.kind, now));
                    c.items.last_mut().ok_or(Error::NotFound)?
                }
            };
            entry.apply(session, clean, now)?;
            Ok(entry.id.clone())
        })?;
        self.item(&id)
    }

    /// Moves an item to the trash. It is purged after 30 days.
    pub fn delete_item(&mut self, id: &str) -> Result<()> {
        self.usable()?;
        self.core.commit(|c, _, now| {
            let e = Self::entry_mut(&mut c.items, id)?;
            e.deleted_at.get_or_insert(now);
            e.auto_saved_at = None;
            Ok(())
        })
    }

    pub fn restore_item(&mut self, id: &str) -> Result<()> {
        self.usable()?;
        self.core.commit(|c, _, now| {
            let e = Self::entry_mut(&mut c.items, id)?;
            e.auto_saved_at = None;
            if e.deleted_at.take().is_some() {
                e.updated_at = now;
            }
            Ok(())
        })
    }

    /// Removes an item for good. Only items already in the trash.
    pub fn purge_item(&mut self, id: &str) -> Result<()> {
        self.usable()?;
        self.core.commit(|c, _, _| {
            let index = c
                .items
                .iter()
                .position(|e| e.id == id)
                .ok_or(Error::NotFound)?;
            if c.items[index].live() {
                return Err(Error::Invalid("item not deleted"));
            }
            c.items.remove(index);
            Ok(())
        })
    }

    pub fn health(&self) -> Health {
        health::report(&self.core.contents.items, self.core.env.now())
    }

    pub fn settings(&self) -> VaultSettings {
        self.core.contents.settings.clone()
    }

    /// Applies the vault's part of a settings patch and saves.
    pub fn set_settings(&mut self, patch: &SettingsPatch) -> Result<VaultSettings> {
        self.usable()?;
        let next = self.core.contents.settings.apply(patch)?;
        if next != self.core.contents.settings {
            let stored = next.clone();
            self.core.commit(|c, _, _| {
                c.settings = stored;
                Ok(())
            })?;
            // A code confirmed under one policy must not carry over to a stricter one.
            self.grant = false;
        }
        Ok(next)
    }

    /// Writes an encrypted copy of the vault as it is on disk now.
    pub fn export_copy(&self, dest: &Path) -> Result<()> {
        let f = &self.core.file;
        let bytes = format::build(&f.header_bytes, &f.ciphertext)?;
        let expected = bytes.clone();
        store::save(dest, &bytes, None, |written| {
            format::parse(written)?;
            if written == expected.as_slice() {
                Ok(())
            } else {
                Err(Error::Corrupt)
            }
        })
    }
}

pub(super) fn new_id() -> Result<String> {
    let bytes: [u8; 16] = random_array()?;
    Ok(uuid::Builder::from_random_bytes(bytes)
        .into_uuid()
        .to_string())
}
