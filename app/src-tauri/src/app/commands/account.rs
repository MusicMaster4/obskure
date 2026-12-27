//! Master password, authenticator and recovery key.

use super::{blocking, Shared};
use crate::app::window;
use crate::error::{ApiError, ApiResult};
use crate::session::{EnrollmentView, NewKey, Phase};
use zeroize::{Zeroize, Zeroizing};

#[tauri::command]
pub async fn change_master(
    app: Shared<'_>,
    current: String,
    next: String,
    code: String,
) -> ApiResult<()> {
    let (current, next) = (Zeroizing::new(current), Zeroizing::new(next));
    blocking(&app, move |a| {
        a.session.change_master(&current, &next, &code)
    })
    .await
}

#[tauri::command]
pub async fn reset_authenticator_begin(
    app: Shared<'_>,
    password: String,
    code: String,
) -> ApiResult<EnrollmentView> {
    let password = Zeroizing::new(password);
    blocking(&app, move |a| {
        a.session.reset_authenticator_begin(&password, &code)
    })
    .await
}

#[tauri::command]
pub async fn reset_authenticator_confirm(app: Shared<'_>, code: String) -> ApiResult<()> {
    blocking(&app, move |a| a.session.reset_authenticator_confirm(&code)).await
}

#[tauri::command]
pub async fn new_recovery_key(
    app: Shared<'_>,
    password: String,
    code: String,
) -> ApiResult<NewKey> {
    let password = Zeroizing::new(password);
    blocking(&app, move |a| a.session.new_recovery_key(&password, &code)).await
}

/// Prints the key the UI is showing: during onboarding or right after a new one.
/// A cancelled print dialog is not an error.
#[tauri::command]
pub async fn print_recovery_key(app: Shared<'_>, groups: Vec<String>) -> ApiResult<()> {
    blocking(&app, move |a| {
        let mut groups = groups;
        let result = (|| {
            if !crate::print::valid(&groups) {
                return Err(ApiError::INVALID);
            }
            if !matches!(a.session.phase_now(), Phase::Onboarding | Phase::Unlocked) {
                return Err(ApiError::LOCKED);
            }
            let owner = window::hwnd(&a.handle);
            a.desktop
                .print(owner, &groups)
                .map(drop)
                .map_err(|_| ApiError::IO)
        })();
        groups.iter_mut().for_each(Zeroize::zeroize);
        result
    })
    .await
}
