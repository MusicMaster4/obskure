//! What the extension asks of the open vault. The saving rules live in the vault; the
//! guard against a browser collecting logins lives here, because it locks the app.

use super::{Effects, Session};
use crate::error::{ApiError, ApiResult};
use obskure_core::{
    generate_for_site, CheckResult, CopyField, Emails, Error as CoreError, Fill, Generated, Otp,
    SavedLogin, Undo, Vault,
};

impl Session {
    /// Username, password and code for a page, after the vault checked the address.
    pub fn fill(&self, id: &str, url: &str) -> ApiResult<Fill> {
        self.hand_out(id, |v| v.fill(id, url))
    }

    /// The current code for a page, after the same check as `fill`.
    pub fn otp_for(&self, id: &str, url: &str) -> ApiResult<Otp> {
        self.hand_out(id, |v| v.otp_for(id, url))
    }

    /// Puts a field on the clipboard for the browser. A password or a code counts as a
    /// login handed out, like `fill`: the clipboard is just another way to collect them.
    pub fn copy_for_browser(&self, id: &str, field: CopyField) -> ApiResult<u32> {
        if matches!(field, CopyField::Username) {
            return self.copy(id, field);
        }
        let copied = self.with_vault(|v, _| {
            let value = v.copy_value(id, field)?;
            if !self.guard().admit(id, self.env.now()) {
                return Ok(None);
            }
            let seconds = v.settings().clipboard_seconds;
            self.clipboard.copy_secret(&value, seconds)?;
            Ok(Some(seconds))
        })?;
        match copied {
            Some(seconds) => Ok(seconds),
            None => {
                self.lock_by_guard();
                Err(ApiError::LOCKED)
            }
        }
    }

    /// Runs `work` and lets the guard count the login. One login too many is dropped
    /// unseen and the app locks.
    fn hand_out<T>(
        &self,
        id: &str,
        work: impl FnOnce(&mut Vault) -> Result<T, CoreError>,
    ) -> ApiResult<T> {
        let admitted = self.with_vault(|v, _| {
            let value = work(v)?;
            let now = self.env.now();
            Ok(self.guard().admit(id, now).then_some(value))
        })?;
        match admitted {
            Some(value) => Ok(value),
            None => {
                self.lock_by_guard();
                Err(ApiError::LOCKED)
            }
        }
    }

    pub fn check_login(&self, url: &str, username: &str, password: &str) -> ApiResult<CheckResult> {
        self.with_vault(|v, _| v.check_login(url, username, password).map_err(Into::into))
    }

    /// A login typed on a page. With `auto` the vault checks its rules again and refuses
    /// with `Busy` when they do not allow saving without asking.
    pub fn save_login(
        &self,
        url: &str,
        title: &str,
        username: &str,
        password: &str,
        id: Option<&str>,
        auto: bool,
    ) -> ApiResult<SavedLogin> {
        let saved = self.with_vault(|v, _| {
            v.save_login(url, title, username, password, id, auto)
                .map_err(Into::into)
        })?;
        self.emit(Effects::ITEMS);
        Ok(saved)
    }

    /// Takes back an automatic save. Only the connection that made it holds `undo`.
    pub fn undo(&self, undo: &Undo) -> ApiResult<()> {
        self.with_vault(|v, _| v.undo(undo).map_err(Into::into))?;
        self.emit(Effects::ITEMS);
        Ok(())
    }

    pub fn emails(&self, url: &str) -> ApiResult<Emails> {
        self.with_vault(|v, _| v.emails(url).map_err(Into::into))
    }

    /// A password for a page. With `url` it is kept in the recent passwords for that host
    /// before it is handed out, so it cannot get lost.
    pub fn generate_for_page(
        &self,
        url: Option<&str>,
        length: Option<u32>,
        symbols: Option<bool>,
    ) -> ApiResult<Generated> {
        let generated = generate_for_site(length, symbols)?;
        self.with_vault(|v, _| match url {
            Some(url) => v
                .remember_generated(Some(url), generated.value())
                .map_err(Into::into),
            None => Ok(()),
        })?;
        Ok(generated)
    }
    /// Keeps a password from `generate_for_page` without a page, now that it goes into the
    /// page at `url`.
    pub fn keep_generated(&self, url: &str, password: &str) -> ApiResult<()> {
        self.with_vault(|v, _| {
            v.remember_generated(Some(url), password)
                .map_err(Into::into)
        })
    }
}
