//! The vault's states. Each is its own type, so code that holds a
//! `LockedVault` or a `PendingVault` has no way to reach an item:
//!
//! ```text
//! Setup --confirm--> SetupConfirmed --finish--> Vault
//! LockedVault --unlock--> PendingVault --verify_code--> Vault --lock--> LockedVault
//! LockedVault --recover--> Restore --confirm--> Vault
//! ```

mod account;
mod bridge;
mod importing;
mod locked;
mod open;
mod pending;
mod restore;
mod setup;
mod slots;

#[cfg(test)]
mod tests;

pub use bridge::{CheckAction, CheckResult, Fill, SearchHit, SiteLogin};
pub use importing::{ImportPlan, ImportPreview};
pub use locked::LockedVault;
pub use open::{CopyField, RevealField, Vault};
pub use pending::PendingVault;
pub use restore::Restore;
pub use setup::{Setup, SetupConfirmed};

use crate::crypto::{self, random_array};
use crate::env::Env;
use crate::error::{Error, Result};
use crate::format::{self, Bytes, Header, VaultBytes};
use crate::items::PURGE_AFTER;
use crate::keys::VaultKey;
use crate::payload::{self, Contents};
use crate::recovery::RecoveryKey;
use crate::sealed::Session;
use crate::store;
use slots::Fresh;
use std::fmt;
use std::path::PathBuf;

/// A failed step. `retry` holds the state to try again from, or `None` when
/// the flow has to start over (too many wrong codes, expired). Boxed so the
/// error side of a `Result` stays small.
pub struct Rejected<T> {
    pub error: Error,
    pub retry: Option<Box<T>>,
}

impl<T> Rejected<T> {
    fn retry(error: Error, state: T) -> Self {
        Rejected {
            error,
            retry: Some(Box::new(state)),
        }
    }

    fn closed(error: Error) -> Self {
        Rejected { error, retry: None }
    }
}

impl<T> fmt::Debug for Rejected<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rejected")
            .field("error", &self.error)
            .field("retry", &self.retry.is_some())
            .finish()
    }
}

/// The states print their name and nothing else, so a stray `{:?}` cannot leak.
macro_rules! opaque_debug {
    ($($t:ty),*) => {$(
        impl fmt::Debug for $t {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($t)).finish_non_exhaustive()
            }
        }
    )*};
}

opaque_debug!(
    LockedVault,
    PendingVault,
    Vault,
    Setup,
    SetupConfirmed,
    Restore,
    ImportPlan
);

impl<T> From<Rejected<T>> for Error {
    fn from(r: Rejected<T>) -> Error {
        r.error
    }
}

/// Decrypted state shared by every state that holds the vault key.
pub(crate) struct Core {
    env: Env,
    path: PathBuf,
    header: Header,
    vk: VaultKey,
    session: Session,
    contents: Contents,
    /// The bytes last read or written, so locking needs no disk access.
    file: VaultBytes,
}

impl Core {
    /// Decrypts a file whose vault key was just unwrapped.
    fn open(env: Env, path: PathBuf, file: VaultBytes, vk: VaultKey) -> Result<Core> {
        let plaintext = crypto::open(
            vk.expose(),
            &file.header.nonce.0,
            &file.header_bytes,
            &file.ciphertext,
        )
        .ok_or(Error::Corrupt)?;
        let session = Session::new()?;
        let contents = payload::load(&plaintext, &session)?;
        Ok(Core {
            env,
            path,
            header: file.header.clone(),
            vk,
            session,
            contents,
            file,
        })
    }

    /// A vault that exists only in memory until it is saved.
    fn create(
        env: Env,
        path: PathBuf,
        header: Header,
        vk: VaultKey,
        session: Session,
        contents: Contents,
    ) -> Core {
        let file = VaultBytes {
            header: header.clone(),
            header_bytes: Vec::new(),
            ciphertext: Vec::new(),
        };
        Core {
            env,
            path,
            header,
            vk,
            session,
            contents,
            file,
        }
    }

    /// Seals everything under a fresh nonce and writes it atomically,
    /// verifying the written file decrypts to the same bytes.
    fn save(&mut self) -> Result<()> {
        let now = self.env.now();
        self.contents.items.retain(|e| {
            e.deleted_at
                .is_none_or(|t| t.saturating_add(PURGE_AFTER) > now)
        });
        self.contents.updated_at = now;
        let plaintext = payload::dump(&self.contents, &self.session)?;
        let mut header = self.header.clone();
        header.nonce = Bytes(random_array()?);
        let header_bytes = serde_json::to_vec(&header).map_err(|_| Error::Corrupt)?;
        let ciphertext =
            crypto::seal(self.vk.expose(), &header.nonce.0, &header_bytes, &plaintext)?;
        let bytes = format::build(&header_bytes, &ciphertext)?;
        let vk = &self.vk;
        store::save(&self.path, &bytes, Some(now), |written| {
            let parsed = format::parse(written)?;
            let opened = crypto::open(
                vk.expose(),
                &parsed.header.nonce.0,
                &parsed.header_bytes,
                &parsed.ciphertext,
            );
            let same = parsed.header_bytes == header_bytes
                && opened.is_some_and(|o| o.as_slice() == plaintext.as_slice());
            if same {
                Ok(())
            } else {
                Err(Error::Corrupt)
            }
        })?;
        self.header = header.clone();
        self.file = VaultBytes {
            header,
            header_bytes,
            ciphertext,
        };
        Ok(())
    }

    /// Applies a change and saves it. If either fails, memory goes back to
    /// what is on disk.
    fn commit<T>(
        &mut self,
        change: impl FnOnce(&mut Contents, &Session, u64) -> Result<T>,
    ) -> Result<T> {
        let snapshot = self.contents.clone();
        let now = self.env.now();
        let value = match change(&mut self.contents, &self.session, now) {
            Ok(v) => v,
            Err(e) => {
                self.contents = snapshot;
                return Err(e);
            }
        };
        if let Err(e) = self.save() {
            self.contents = snapshot;
            return Err(e);
        }
        Ok(value)
    }

    /// New vault key, new salt, new device secret, new slots, then save.
    /// With `forget_backups`, backups sealed under the old keys are deleted,
    /// since they would still open with the old password or recovery key.
    fn rotate(
        &mut self,
        fresh: &Fresh,
        recovery: &RecoveryKey,
        forget_backups: bool,
        change: impl FnOnce(&mut Contents, &Session) -> Result<()>,
    ) -> Result<()> {
        let vk = VaultKey::generate()?;
        let header = slots::build_header(&self.env, self.header.vault_id.0, fresh, &vk, recovery)?;
        let snapshot = self.contents.clone();
        if let Err(e) = change(&mut self.contents, &self.session) {
            self.contents = snapshot;
            return Err(e);
        }
        let old_header = std::mem::replace(&mut self.header, header);
        let old_vk = std::mem::replace(&mut self.vk, vk);
        if let Err(e) = self.save() {
            self.header = old_header;
            self.vk = old_vk;
            self.contents = snapshot;
            return Err(e);
        }
        if forget_backups {
            // The new vault is in place; a backup that refuses to go away must not undo that.
            let _ = store::remove_backups(&self.path);
        }
        Ok(())
    }

    fn lock(self) -> LockedVault {
        LockedVault::from_parts(self.env, self.path, self.file)
    }
}
