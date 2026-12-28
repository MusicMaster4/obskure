//! The vault's one owner.
//!
//! Every state lives in [`Inner`] behind one mutex. Quick work (reading items, saving
//! one) runs under it. Slow work (Argon2, a TPM call) checks the state out instead: it
//! moves the state onto the worker thread, leaves `Busy` with the phase to report, and
//! releases the lock. Anything else that needs the vault waits until it is checked
//! back in; `state()` never waits. A lock requested meanwhile is applied on check-in.
//!
//! Effects for the UI and the extension are sent after the lock is released, so a
//! listener may call back in without deadlocking.

mod bridge;
mod flows;
mod guard;
mod ops;
mod state;
mod trust;

pub use flows::{EnrollmentView, NewKey};
pub use state::{AppState, Phase};

use crate::clipboard::Clipboard;
use crate::error::{ApiError, ApiResult};
use guard::Guard;
use obskure_core::{
    Env, Error as CoreError, ImportPlan, LockedVault, PendingVault, Provider, Restore, Setup,
    SetupConfirmed, Vault,
};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Where the session's effects go: the window and the extension connections.
pub trait Sink: Send + Sync {
    fn state(&self, state: &AppState);
    /// Items changed.
    fn items(&self);
    /// The vault just opened.
    fn opened(&self);
    /// The vault just closed.
    fn locked(&self);
}

/// Which Argon2 parameters new vaults get.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kdf {
    Real,
    /// Tiny parameters. Only in builds with the `test-support` feature.
    #[cfg(feature = "test-support")]
    Test,
}

pub struct Parts {
    pub env: Env,
    pub vault_path: PathBuf,
    /// Milliseconds since the last input to Windows.
    pub idle: Box<dyn Fn() -> u64 + Send + Sync>,
    /// The device provider, without waiting for the device to be ready.
    pub provider: Box<dyn Fn() -> Provider + Send + Sync>,
    pub sink: Arc<dyn Sink>,
    pub clipboard: Arc<Clipboard>,
    pub version: String,
    pub kdf: Kdf,
}

pub struct Session {
    pub(crate) phone: crate::phone::Phone,
    env: Env,
    vault_path: PathBuf,
    idle: Box<dyn Fn() -> u64 + Send + Sync>,
    provider: Box<dyn Fn() -> Provider + Send + Sync>,
    sink: Arc<dyn Sink>,
    clipboard: Arc<Clipboard>,
    version: String,
    kdf: Kdf,
    inner: Mutex<Inner>,
    returned: Condvar,
    published: Mutex<Option<AppState>>,
    /// When `confirm_code` last succeeded. Loosening `codeForSecrets` spends it, so
    /// switching the gate off takes a code like the secrets it guards.
    code_grant: Mutex<Option<u64>>,
    /// Logins handed to browsers lately. Taken after `inner`, never before.
    guard: Mutex<Guard>,
}

pub(crate) enum Stage {
    Onboarding,
    /// A vault file exists but cannot be read.
    Broken(CoreError),
    Locked(Box<LockedVault>),
    Code(Box<PendingVault>),
    Unlocked(Box<Vault>),
    /// Checked out by slow work.
    Busy(Phase),
}

impl Stage {
    fn phase(&self) -> Phase {
        match self {
            Stage::Onboarding => Phase::Onboarding,
            Stage::Broken(_) | Stage::Locked(_) => Phase::Locked,
            Stage::Code(_) => Phase::Code,
            Stage::Unlocked(_) => Phase::Unlocked,
            Stage::Busy(phase) => *phase,
        }
    }
}

pub(crate) enum SetupStep {
    Begun(Box<Setup>),
    Confirmed(Box<SetupConfirmed>),
}

/// What `state()` reports about the vault file, kept while the stage is checked out.
#[derive(Debug, Clone, Copy)]
struct Info {
    sealed_by: Provider,
    needs_recovery: bool,
}

pub(crate) struct Inner {
    stage: Stage,
    info: Info,
    setup: Option<SetupStep>,
    restore: Option<(Box<Restore>, PathBuf)>,
    import: Option<(ImportPlan, PathBuf)>,
    lock_requested: bool,
    resume_pending: bool,
    trusted_until: Option<u64>,
    /// The vault's autoLockMinutes, remembered while it is closed.
    lock_minutes: u32,
    /// The last save did not reach the disk. Kept while locked: what it reports is still true.
    save_failed: bool,
    /// Locked by the guard, until the next unlock.
    locked_by_guard: bool,
}

/// What to tell listeners once the lock is released.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Effects {
    pub state: bool,
    pub items: bool,
    pub opened: bool,
    pub locked: bool,
}

impl Effects {
    pub const STATE: Effects = Effects {
        state: true,
        items: false,
        opened: false,
        locked: false,
    };
    pub const OPENED: Effects = Effects {
        state: true,
        items: true,
        opened: true,
        locked: false,
    };
    pub const ITEMS: Effects = Effects {
        state: false,
        items: true,
        opened: false,
        locked: false,
    };
}

const DEFAULT_LOCK_MINUTES: u32 = 10;

fn lock_stage(stage: Stage) -> Stage {
    match stage {
        Stage::Unlocked(v) => Stage::Locked(Box::new(v.lock())),
        Stage::Code(p) => Stage::Locked(Box::new(p.lock())),
        other => other,
    }
}

/// A stage checked out for slow work. Checked back in when finished or dropped, so a
/// panic in the work cannot leave the session busy forever.
pub(crate) struct Lease<'a> {
    session: &'a Session,
    stage: Option<Stage>,
}

impl Lease<'_> {
    fn stage(&mut self) -> &mut Stage {
        self.stage
            .as_mut()
            .expect("lease holds a stage until finished")
    }

    fn finish(mut self, stage: Stage) {
        self.stage = None;
        self.session.check_in(stage);
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if let Some(stage) = self.stage.take() {
            self.session.check_in(stage);
        }
    }
}

impl Session {
    pub fn new(parts: Parts) -> Session {
        let stage = match LockedVault::open(&parts.env, &parts.vault_path) {
            Ok(locked) => Stage::Locked(Box::new(locked)),
            Err(CoreError::Io(std::io::ErrorKind::NotFound)) => Stage::Onboarding,
            Err(e) => Stage::Broken(e),
        };
        let info = Info {
            sealed_by: (parts.provider)(),
            needs_recovery: false,
        };
        let session = Session {
            phone: crate::phone::Phone::new(&parts.vault_path),
            env: parts.env,
            vault_path: parts.vault_path,
            idle: parts.idle,
            provider: parts.provider,
            sink: parts.sink,
            clipboard: parts.clipboard,
            version: parts.version,
            kdf: parts.kdf,
            inner: Mutex::new(Inner {
                stage: Stage::Onboarding,
                info,
                setup: None,
                restore: None,
                import: None,
                lock_requested: false,
                resume_pending: true,
                trusted_until: None,
                lock_minutes: DEFAULT_LOCK_MINUTES,
                save_failed: false,
                locked_by_guard: false,
            }),
            returned: Condvar::new(),
            published: Mutex::new(None),
            code_grant: Mutex::new(None),
            guard: Mutex::new(Guard::default()),
        };
        let mut g = session.inner();
        session.set_stage(&mut g, stage);
        drop(g);
        session
    }

    pub fn env(&self) -> &Env {
        &self.env
    }

    pub fn clipboard(&self) -> &Clipboard {
        &self.clipboard
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The lock, once no slow work holds the stage.
    fn ready(&self) -> MutexGuard<'_, Inner> {
        let mut g = self.inner();
        while matches!(g.stage, Stage::Busy(_)) {
            g = self.returned.wait(g).unwrap_or_else(|p| p.into_inner());
        }
        g
    }

    fn set_stage(&self, g: &mut Inner, stage: Stage) {
        g.info = match &stage {
            Stage::Locked(l) => Info {
                sealed_by: l.sealed_by(),
                needs_recovery: l.needs_recovery(),
            },
            Stage::Unlocked(v) => {
                g.lock_minutes = v.settings().auto_lock_minutes;
                g.save_failed = v.save_failed();
                g.locked_by_guard = false;
                Info {
                    sealed_by: v.sealed_by(),
                    needs_recovery: false,
                }
            }
            Stage::Code(_) => Info {
                needs_recovery: false,
                ..g.info
            },
            Stage::Onboarding | Stage::Broken(_) => Info {
                sealed_by: (self.provider)(),
                needs_recovery: false,
            },
            Stage::Busy(_) => g.info,
        };
        g.stage = stage;
    }

    /// Checks out the stage if `accept` likes it.
    fn lease(&self, accept: impl Fn(&Stage) -> bool, otherwise: ApiError) -> ApiResult<Lease<'_>> {
        let mut g = self.ready();
        if !accept(&g.stage) {
            return Err(otherwise);
        }
        let phase = g.stage.phase();
        let stage = std::mem::replace(&mut g.stage, Stage::Busy(phase));
        Ok(Lease {
            session: self,
            stage: Some(stage),
        })
    }

    fn check_in(&self, stage: Stage) {
        let mut g = self.inner();
        let locking = std::mem::take(&mut g.lock_requested);
        let stage = if locking { lock_stage(stage) } else { stage };
        self.set_stage(&mut g, stage);
        drop(g);
        self.returned.notify_all();
        if locking {
            self.emit(Effects {
                locked: true,
                state: true,
                ..Effects::default()
            });
        }
    }

    pub(crate) fn emit(&self, fx: Effects) {
        if fx.locked {
            self.clipboard.clear_now();
            self.sink.locked();
        }
        if fx.opened {
            self.sink.opened();
        }
        if fx.items {
            self.sink.items();
        }
        if fx.state {
            self.publish();
        }
    }

    /// Sends the state, and remembers it so the ticker only sends real changes.
    pub fn publish(&self) {
        let state = self.state();
        *self.published.lock().unwrap_or_else(|p| p.into_inner()) = Some(state.clone());
        self.sink.state(&state);
    }

    /// Closes the vault and forgets every flow in progress. Safe to call at any time.
    pub fn lock(&self) {
        self.close(false);
    }

    /// Drop everything in memory but retain the local sign-in across Windows locks and exits.
    pub fn pause(&self) {
        self.close(true);
    }

    fn close(&self, resume: bool) {
        let mut g = self.inner();
        self.phone.cancel_invite();
        g.resume_pending = resume && (g.trusted_until.is_some() || g.resume_pending);
        if !resume {
            self.forget(&mut g);
        }
        g.setup = None;
        g.restore = None;
        g.import = None;
        *self.code_grant.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.guard().clear();
        let was = g.stage.phase();
        let fx = if let Stage::Busy(phase) = g.stage {
            // The vault closes when the work returns it. Report it locked already.
            g.lock_requested = true;
            if matches!(phase, Phase::Unlocked | Phase::Code) {
                g.stage = Stage::Busy(Phase::Locked);
            }
            Effects::STATE
        } else {
            let stage = std::mem::replace(&mut g.stage, Stage::Onboarding);
            self.set_stage(&mut g, lock_stage(stage));
            Effects {
                locked: matches!(was, Phase::Unlocked | Phase::Code),
                state: true,
                ..Effects::default()
            }
        };
        drop(g);
        self.emit(fx);
    }

    /// Locks because a browser asked for too many logins, and says so in the state.
    pub(crate) fn lock_by_guard(&self) {
        self.inner().locked_by_guard = true;
        self.lock();
    }

    fn guard(&self) -> MutexGuard<'_, Guard> {
        self.guard.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// True while the vault is open (or opening work is returning it open).
    pub fn is_unlocked(&self) -> bool {
        self.inner().stage.phase() == Phase::Unlocked
    }

    /// Runs quick work on the open vault. A vault that refuses everything after too
    /// many wrong codes is locked.
    pub(crate) fn with_vault<T>(
        &self,
        work: impl FnOnce(&mut Vault, &mut Option<(ImportPlan, PathBuf)>) -> Result<T, ApiError>,
    ) -> ApiResult<T> {
        let mut g = self.ready();
        if g.trusted_until.is_some() && !g.trusted(self.env.now()) {
            drop(g);
            self.lock();
            return Err(ApiError::LOCKED);
        }
        let inner = &mut *g;
        let was_failing = inner.save_failed;
        let result = match &mut inner.stage {
            Stage::Unlocked(v) => {
                let result = work(v, &mut inner.import);
                inner.lock_minutes = v.settings().auto_lock_minutes;
                inner.save_failed = v.save_failed();
                result
            }
            _ => Err(ApiError::LOCKED),
        };
        let disk_news = inner.save_failed != was_failing;
        drop(g);
        if result.as_ref().is_err_and(ApiError::spends_vault) {
            self.lock();
        } else if disk_news {
            self.emit(Effects::STATE);
        }
        result
    }

    /// Runs slow work on the open vault with the stage checked out.
    pub(crate) fn with_vault_out<T>(
        &self,
        work: impl FnOnce(&mut Vault) -> Result<T, ApiError>,
    ) -> ApiResult<T> {
        let mut lease = self.lease(|s| matches!(s, Stage::Unlocked(_)), ApiError::LOCKED)?;
        let expired = {
            let g = self.inner();
            g.trusted_until.is_some() && !g.trusted(self.env.now())
        };
        if expired {
            self.lock();
            return Err(ApiError::LOCKED);
        }
        let result = match lease.stage() {
            Stage::Unlocked(v) => work(v),
            _ => unreachable!("accepted above"),
        };
        drop(lease);
        if result.as_ref().is_err_and(ApiError::spends_vault) {
            self.lock();
        }
        result
    }

    /// Called every second: auto-lock after the idle time, end an expired code step,
    /// and send the state when something the UI shows has moved.
    pub fn tick(&self) {
        let now = self.env.now();
        let g = self.inner();
        let lock = match &g.stage {
            Stage::Unlocked(_) if g.trusted_until.is_some() => !g.trusted(now),
            Stage::Unlocked(_) => (self.idle)() >= u64::from(g.lock_minutes) * 60_000,
            Stage::Code(p) => now > p.expires_at(),
            _ => false,
        };
        drop(g);
        if lock {
            self.lock();
        }
        self.clipboard.tick();
        let state = self.state();
        let stale = match &*self.published.lock().unwrap_or_else(|p| p.into_inner()) {
            Some(last) => last.differs(&state),
            None => true,
        };
        if stale {
            self.publish();
        }
    }

    /// Re-reads what the state reports about the device, once it is ready.
    pub fn refresh_device(&self) {
        let mut g = self.inner();
        if matches!(g.stage, Stage::Onboarding | Stage::Broken(_)) {
            g.info.sealed_by = (self.provider)();
        }
        drop(g);
        self.publish();
    }
}

#[cfg(all(test, feature = "test-support"))]
mod bridge_tests;
#[cfg(all(test, feature = "test-support"))]
pub(crate) mod tests;
