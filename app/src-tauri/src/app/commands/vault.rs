//! State, onboarding, recovery, unlocking and locking.

use super::{blocking, Shared};
use crate::app::window;
use crate::desktop::Filter;
use crate::error::ApiResult;
use crate::session::{AppState, EnrollmentView};
use obskure_core::{strength as rate, RecoveryKeyView, Strength};
use std::path::PathBuf;
use tauri::Manager;
use zeroize::Zeroizing;

pub const VAULT_FILTER: Filter = Filter {
    name: "Obskure vault",
    extensions: &["obsk"],
};

#[tauri::command]
pub async fn get_state(app: Shared<'_>) -> ApiResult<AppState> {
    Ok(app.session.state())
}

#[tauri::command]
pub async fn strength(app: Shared<'_>, password: String) -> ApiResult<Strength> {
    let password = Zeroizing::new(password);
    blocking(&app, move |_| Ok(rate(&password))).await
}

#[tauri::command]
pub async fn setup_begin(app: Shared<'_>, password: String) -> ApiResult<EnrollmentView> {
    let password = Zeroizing::new(password);
    blocking(&app, move |a| a.session.setup_begin(&password)).await
}

#[tauri::command]
pub async fn setup_confirm(app: Shared<'_>, code: String) -> ApiResult<RecoveryKeyView> {
    blocking(&app, move |a| a.session.setup_confirm(&code)).await
}

#[tauri::command]
pub async fn setup_finish(app: Shared<'_>, answers: [String; 2]) -> ApiResult<()> {
    let answers = answers.map(Zeroizing::new);
    blocking(&app, move |a| {
        a.session.setup_finish([&answers[0], &answers[1]])
    })
    .await
}

#[tauri::command]
pub async fn setup_cancel(app: Shared<'_>) -> ApiResult<()> {
    app.session.setup_cancel();
    Ok(())
}

#[tauri::command]
pub async fn pick_vault(app: Shared<'_>) -> ApiResult<Option<String>> {
    blocking(&app, |a| {
        let owner = a.handle.get_webview_window(window::LABEL);
        let picked = a
            .desktop
            .pick_file(owner.as_ref(), "Open vault", VAULT_FILTER);
        Ok(picked.map(|p| p.to_string_lossy().into_owned()))
    })
    .await
}

#[tauri::command]
pub async fn recover_begin(
    app: Shared<'_>,
    path: Option<String>,
    password: String,
    recovery_key: String,
) -> ApiResult<EnrollmentView> {
    let (password, key) = (Zeroizing::new(password), Zeroizing::new(recovery_key));
    blocking(&app, move |a| {
        a.session
            .recover_begin(path.map(PathBuf::from), &password, &key)
    })
    .await
}

#[tauri::command]
pub async fn recover_confirm(app: Shared<'_>, code: String) -> ApiResult<()> {
    blocking(&app, move |a| a.session.recover_confirm(&code)).await
}

#[tauri::command]
pub async fn unlock(app: Shared<'_>, password: String) -> ApiResult<()> {
    let password = Zeroizing::new(password);
    blocking(&app, move |a| a.session.unlock(&password)).await
}

#[tauri::command]
pub async fn verify_code(app: Shared<'_>, code: String, remember: Option<bool>) -> ApiResult<()> {
    blocking(&app, move |a| {
        a.session.sign_in(&code, remember.unwrap_or(false))
    })
    .await
}

#[tauri::command]
pub async fn lock(app: Shared<'_>) -> ApiResult<()> {
    blocking(&app, |a| {
        if a.session.state().phase == crate::session::Phase::Code {
            a.session.lock();
        } else {
            a.session.lock_now();
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn confirm_code(app: Shared<'_>, code: String) -> ApiResult<()> {
    blocking(&app, move |a| a.session.confirm_code(&code)).await
}
