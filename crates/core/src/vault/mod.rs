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
mod phone;
mod recent;
mod restore;
mod saving;
mod setup;
mod slots;
mod trust;

#[cfg(test)]
mod disk_tests;
#[cfg(test)]
mod saving_tests;
#[cfg(test)]
mod tests;

pub use bridge::{Emails, Fill, SearchHit, SiteLogin};
pub use importing::{ImportPlan, ImportPreview};
pub use locked::LockedVault;
pub use open::{CopyField, RevealField, Vault};
pub use pending::PendingVault;
pub use phone::{PhoneInvite, PhoneLink};
pub use restore::Restore;
pub use saving::{CheckAction, CheckResult, SavedLogin, Undo};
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
    ImportPlan,
    Undo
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
    /// The last save did not reach the disk.
    save_failed: bool,
    /// Backups sealed under other keys may still be there.
    prune_pending: bool,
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
            save_failed: false,
            prune_pending: true,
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
            save_failed: false,
            prune_pending: false,
        }
    }

    /// Seals everything under a fresh nonce and writes it atomically, verifying the
    /// written file decrypts to the same bytes. Then removes stale backups if any may
    /// be left, whether or not the write worked: a full disk needs the room.
    fn save(&mut self) -> Result<()> {
        let saved = self.write();
        self.save_failed = saved.is_err();
        self.prune_backups();
        saved
    }

    fn write(&mut self) -> Result<()> {
        let now = self.env.now();
        self.contents.items.retain(|e| {
            e.deleted_at
                .is_none_or(|t| t.saturating_add(PURGE_AFTER) > now)
        });
        self.contents.generated.retain(|g| g.fresh(now));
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

    /// Applies a change that must not be lost to a failing disk, such as a spent
    /// authenticator step or a password just handed out. If the save fails, memory
    /// keeps the change, `save_failed` says so, and the next save that works writes it.
    fn commit_or_keep<T>(
        &mut self,
        change: impl FnOnce(&mut Contents, &Session, u64) -> Result<T>,
    ) -> Result<T> {
        let snapshot = self.contents.clone();
        let now = self.env.now();
        match change(&mut self.contents, &self.session, now) {
            Ok(value) => {
                let _ = self.save();
                Ok(value)
            }
            Err(e) => {
                self.contents = snapshot;
                Err(e)
            }
        }
    }

    /// Deletes backups of this vault sealed under other keys: they would still open
    /// with an old password or recovery key. Known by their header, never by name or
    /// date. Tried after every save until none is left, and on every unlock.
    fn prune_backups(&mut self) {
        if !self.prune_pending {
            return;
        }
        let (id, salt) = (self.header.vault_id.0, self.header.kdf.salt.0);
        let stale = |h: &format::Header| h.vault_id.0 == id && h.kdf.salt.0 != salt;
        if store::remove_backups_where(&self.path, stale) == Ok(true) {
            self.prune_pending = false;
        }
    }

    /// New vault key, new salt, new device secret, new slots, then save. Backups
    /// sealed under the old keys go with the save.
    fn rotate(
        &mut self,
        fresh: &Fresh,
        recovery: &RecoveryKey,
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
        // Not `save`: pruning against the new header before it is on disk would delete
        // every backup of the vault that is still in place.
        if let Err(e) = self.write() {
            self.header = old_header;
            self.vk = old_vk;
            self.contents = snapshot;
            self.save_failed = true;
            return Err(e);
        }
        self.save_failed = false;
        self.prune_pending = true;
        self.prune_backups();
        Ok(())
    }

    fn lock(self) -> LockedVault {
        LockedVault::from_parts(self.env, self.path, self.file)
    }
}
