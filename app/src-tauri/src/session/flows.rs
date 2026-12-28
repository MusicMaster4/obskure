//! Onboarding, unlocking, recovery and account changes: the flows that run Argon2.

use super::{Effects, Kdf, Lease, Phase, Session, SetupStep, Stage};
use crate::error::{ApiError, ApiResult};
use obskure_core::{
    Enrollment, Error as CoreError, LockedVault, RecoveryGroups, RecoveryKeyView, Setup,
};
use serde::ser::{Serialize, SerializeStruct, Serializer};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The `Enrollment` of `app/src/lib/api.ts`.
pub struct EnrollmentView {
    secret: Zeroizing<String>,
    qr: Vec<Zeroizing<String>>,
}

impl EnrollmentView {
    fn of(e: &Enrollment) -> ApiResult<EnrollmentView> {
        Ok(EnrollmentView {
            secret: e.secret(),
            qr: crate::qr::rows(&e.uri()).ok_or(ApiError::INVALID)?,
        })
    }

    pub fn secret(&self) -> &str {
        &self.secret
    }
}

impl Serialize for EnrollmentView {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let rows: Vec<&str> = self.qr.iter().map(|r| r.as_str()).collect();
        let mut s = serializer.serialize_struct("Enrollment", 2)?;
        s.serialize_field("secret", self.secret.as_str())?;
        s.serialize_field("qr", &rows)?;
        s.end()
    }
}

/// `{ groups }` for `newRecoveryKey`.
#[derive(serde::Serialize)]
pub struct NewKey {
    pub groups: RecoveryGroups,
}

fn make_parent(path: &Path) -> ApiResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

impl Session {
    fn begin_setup(&self, password: &str) -> Result<Setup, CoreError> {
        match self.kdf {
            Kdf::Real => Setup::begin(&self.env, password),
            #[cfg(feature = "test-support")]
            Kdf::Test => Setup::begin_with_test_kdf(&self.env, password),
        }
    }

    fn phase(&self) -> Phase {
        self.inner().stage.phase()
    }

    /// Reads the vault file again, after the code step ended without opening it.
    fn reopen(&self) -> Stage {
        match LockedVault::open(&self.env, &self.vault_path) {
            Ok(locked) => Stage::Locked(Box::new(locked)),
            Err(CoreError::Io(std::io::ErrorKind::NotFound)) => Stage::Onboarding,
            Err(e) => Stage::Broken(e),
        }
    }

    /// A file that could not be read at startup (held by a scanner or a sync tool) is
    /// read again before an attempt to open it. Only a readable vault replaces the
    /// error: a file that vanished meanwhile never turns into onboarding here.
    fn retry_broken(&self) {
        let mut g = self.ready();
        if matches!(g.stage, Stage::Broken(_)) {
            if let stage @ Stage::Locked(_) = self.reopen() {
                self.set_stage(&mut g, stage);
            }
        }
    }

    pub fn setup_begin(&self, password: &str) -> ApiResult<EnrollmentView> {
        if self.phase() != Phase::Onboarding {
            return Err(ApiError::INVALID);
        }
        let setup = self.begin_setup(password)?;
        let view = EnrollmentView::of(setup.enrollment())?;
        let mut g = self.inner();
        if g.stage.phase() != Phase::Onboarding {
            return Err(ApiError::INVALID);
        }
        g.setup = Some(SetupStep::Begun(Box::new(setup)));
        Ok(view)
    }

    pub fn setup_confirm(&self, code: &str) -> ApiResult<RecoveryKeyView> {
        let mut g = self.inner();
        let setup = match g.setup.take() {
            Some(SetupStep::Begun(setup)) => setup,
            other => {
                g.setup = other;
                return Err(ApiError::EXPIRED);
            }
        };
        match setup.confirm(code) {
            Ok(confirmed) => {
                let view = confirmed.recovery_key();
                g.setup = Some(SetupStep::Confirmed(Box::new(confirmed)));
                Ok(view)
            }
            Err(rejected) => {
                g.setup = rejected.retry.map(SetupStep::Begun);
                Err(rejected.error.into())
            }
        }
    }

    pub fn setup_finish(&self, answers: [&str; 2]) -> ApiResult<()> {
        let lease = self.lease(|s| matches!(s, Stage::Onboarding), ApiError::INVALID)?;
        let confirmed = {
            let mut g = self.inner();
            match g.setup.take() {
                Some(SetupStep::Confirmed(c)) => c,
                other => {
                    g.setup = other;
                    return Err(ApiError::EXPIRED);
                }
            }
        };
        if let Err(e) = make_parent(&self.vault_path) {
            self.inner().setup = Some(SetupStep::Confirmed(confirmed));
            return Err(e);
        }
        match confirmed.finish(answers, &self.vault_path) {
            Ok(vault) => {
                self.forget(&mut self.inner());
                let _ = self.phone.forget();
                lease.finish(Stage::Unlocked(Box::new(vault)));
                self.emit(Effects::OPENED);
                Ok(())
            }
            Err(rejected) => {
                self.inner().setup = rejected.retry.map(SetupStep::Confirmed);
                Err(rejected.error.into())
            }
        }
    }

    pub fn setup_cancel(&self) {
        self.inner().setup = None;
    }

    pub fn unlock(&self, password: &str) -> ApiResult<()> {
        self.retry_broken();
        let mut lease = self.lease(
            |s| matches!(s, Stage::Locked(_) | Stage::Broken(_)),
            ApiError::INVALID,
        )?;
        let result = match lease.stage() {
            Stage::Locked(locked) => locked.unlock(password).map_err(ApiError::from),
            Stage::Broken(e) => Err((*e).into()),
            _ => unreachable!("accepted above"),
        };
        match result {
            Ok(pending) => {
                lease.finish(Stage::Code(Box::new(pending)));
                self.emit(Effects::STATE);
                Ok(())
            }
            Err(e) => {
                drop(lease);
                // A wrong password may have started a wait.
                self.emit(Effects::STATE);
                Err(e)
            }
        }
    }

    pub fn verify_code(&self, code: &str) -> ApiResult<()> {
        self.sign_in(code, false)
    }

    pub fn sign_in(&self, code: &str, remember: bool) -> ApiResult<()> {
        let mut g = self.ready();
        let stage = std::mem::replace(&mut g.stage, Stage::Onboarding);
        let pending = match stage {
            Stage::Code(pending) => pending,
            other => {
                g.stage = other;
                return Err(ApiError::EXPIRED);
            }
        };
        match pending.verify_code(code) {
            Ok(vault) => {
                if remember {
                    self.remember(&mut g, &vault);
                } else {
                    self.forget(&mut g);
                }
                self.set_stage(&mut g, Stage::Unlocked(Box::new(vault)));
                drop(g);
                self.emit(Effects::OPENED);
                Ok(())
            }
            Err(rejected) => {
                match rejected.retry {
                    Some(pending) => g.stage = Stage::Code(pending),
                    None => {
                        let stage = self.reopen();
                        self.set_stage(&mut g, stage);
                    }
                }
                drop(g);
                // Back to the password, or a wrong code that may have started a wait.
                self.emit(Effects::STATE);
                Err(rejected.error.into())
            }
        }
    }

    pub fn confirm_code(&self, code: &str) -> ApiResult<()> {
        let result = self.with_vault(|v, _| v.confirm_code(code).map_err(Into::into));
        if result.is_err() {
            // A wrong code may have started a wait.
            self.emit(Effects::STATE);
        }
        result?;
        self.grant_code();
        Ok(())
    }

    /// `path` None recovers the vault on this computer; a path is a vault picked from
    /// disk during onboarding, restored into this computer's vault file.
    pub fn recover_begin(
        &self,
        path: Option<PathBuf>,
        password: &str,
        recovery_key: &str,
    ) -> ApiResult<EnrollmentView> {
        let restore = match path {
            Some(path) => {
                if self.phase() != Phase::Onboarding {
                    return Err(ApiError::INVALID);
                }
                let picked = LockedVault::open(&self.env, &path)?;
                let result = picked.recover(password, recovery_key);
                self.emit(Effects::STATE);
                result?
            }
            None => {
                self.retry_broken();
                let mut lease: Lease<'_> = self.lease(
                    |s| matches!(s, Stage::Locked(_) | Stage::Broken(_)),
                    ApiError::INVALID,
                )?;
                let result = match lease.stage() {
                    Stage::Locked(locked) => locked.recover(password, recovery_key),
                    Stage::Broken(e) => Err(*e),
                    _ => unreachable!("accepted above"),
                };
                drop(lease);
                self.emit(Effects::STATE);
                result?
            }
        };
        let view = EnrollmentView::of(restore.enrollment())?;
        self.inner().restore = Some((Box::new(restore), self.vault_path.clone()));
        Ok(view)
    }

    pub fn recover_confirm(&self, code: &str) -> ApiResult<()> {
        let lease = self.lease(
            |s| matches!(s, Stage::Onboarding | Stage::Locked(_) | Stage::Broken(_)),
            ApiError::INVALID,
        )?;
        let Some((restore, dest)) = self.inner().restore.take() else {
            return Err(ApiError::EXPIRED);
        };
        if let Err(e) = make_parent(&dest) {
            self.inner().restore = Some((restore, dest));
            return Err(e);
        }
        match restore.confirm(code, &dest) {
            Ok(vault) => {
                self.forget(&mut self.inner());
                let _ = self.phone.forget();
                lease.finish(Stage::Unlocked(Box::new(vault)));
                self.emit(Effects::OPENED);
                Ok(())
            }
            Err(rejected) => {
                if let Some(restore) = rejected.retry {
                    self.inner().restore = Some((restore, dest));
                }
                Err(rejected.error.into())
            }
        }
    }

    pub fn change_master(&self, current: &str, next: &str, code: &str) -> ApiResult<()> {
        let result =
            self.with_vault_out(|v| v.change_master(current, next, code).map_err(Into::into));
        if result.is_ok() {
            self.forget(&mut self.inner());
            let _ = self.phone.forget();
        }
        self.emit(Effects::STATE);
        result
    }

    pub fn reset_authenticator_begin(
        &self,
        password: &str,
        code: &str,
    ) -> ApiResult<EnrollmentView> {
        let result = self
            .with_vault_out(|v| EnrollmentView::of(v.reset_authenticator_begin(password, code)?));
        self.emit(Effects::STATE);
        result
    }

    pub fn reset_authenticator_confirm(&self, code: &str) -> ApiResult<()> {
        self.with_vault(|v, _| Ok(v.reset_authenticator_confirm(code)?))?;
        self.forget(&mut self.inner());
        self.publish();
        Ok(())
    }

    pub fn new_recovery_key(&self, password: &str, code: &str) -> ApiResult<NewKey> {
        let result = self.with_vault_out(|v| {
            Ok(NewKey {
                groups: v.new_recovery_key(password, code)?,
            })
        });
        if result.is_ok() {
            self.forget(&mut self.inner());
            let _ = self.phone.forget();
        }
        self.emit(Effects::STATE);
        result
    }
}
