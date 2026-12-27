//! Recent passwords: what Obskure generated and handed out, so none is ever lost.

use super::bridge::page;
use super::open::{new_id, Vault};
use crate::error::{Error, Result};
use crate::items::MAX_PASSWORD;
use crate::recent::{self, GeneratedEntry, Recent, MAX_HOST};
use crate::recovery::RecoveryKey;
use crate::sealed::Field;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

impl Vault {
    /// Newest first.
    pub fn generated(&self) -> Vec<GeneratedEntry> {
        let now = self.core.env.now();
        self.core
            .contents
            .generated
            .iter()
            .filter(|g| g.fresh(now))
            .map(Recent::entry)
            .collect()
    }

    /// Keeps a password Obskure generated and handed out: for the page at `url`, or copied
    /// in the app when `url` is `None`. Kept in memory even when the disk refuses it. The
    /// vault's own recovery key, copied from Settings, is not a password and is not kept.
    pub fn remember_generated(&mut self, url: Option<&str>, password: &str) -> Result<()> {
        self.usable()?;
        if password.is_empty() || password.len() > MAX_PASSWORD {
            return Err(Error::Invalid("password"));
        }
        let host = match url {
            Some(url) => page(url)?.display_host(),
            None if self.is_recovery_key(password)? => return Ok(()),
            None => String::new(),
        };
        if host.len() > MAX_HOST {
            return Err(Error::Invalid("url"));
        }
        let id = new_id()?;
        self.core.commit_or_keep(|c, session, now| {
            let entry = Recent {
                password: session.seal(Field::Generated, &id, password.as_bytes())?,
                fingerprint: session.fingerprint(password.as_bytes()),
                id,
                host,
                created_at: now,
            };
            recent::add(&mut c.generated, entry);
            Ok(())
        })
    }

    fn is_recovery_key(&self, text: &str) -> Result<bool> {
        let Ok(typed) = RecoveryKey::parse(text) else {
            return Ok(false);
        };
        let own = self.core.contents.recovery_key(&self.core.session)?;
        Ok(typed.bytes().ct_eq(own.bytes()).into())
    }

    /// One recent password, if `codeForSecrets` allows it now, like `reveal`.
    pub fn reveal_generated(&mut self, id: &str) -> Result<Zeroizing<String>> {
        let now = self.core.env.now();
        let sealed = self
            .core
            .contents
            .generated
            .iter()
            .find(|g| g.id == id && g.fresh(now))
            .map(|g| g.password.clone())
            .ok_or(Error::NotFound)?;
        self.authorize()?;
        self.core.session.open_str(Field::Generated, id, &sealed)
    }

    pub fn clear_generated(&mut self) -> Result<()> {
        self.usable()?;
        self.core.commit(|c, _, _| {
            c.generated.clear();
            Ok(())
        })
    }
}
