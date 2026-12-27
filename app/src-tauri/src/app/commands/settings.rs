//! Settings: four live in the vault, `launchAtLogin` and `autoUpdate` in settings.json.

use super::{blocking, Shared};
use crate::app::state::App;
use crate::config::AppSettings;
use crate::error::ApiResult;
use obskure_core::{Settings, SettingsPatch, VaultSettings};

fn merged(vault: VaultSettings, app: AppSettings) -> Settings {
    Settings {
        vault,
        launch_at_login: app.launch_at_login,
        auto_update: app.auto_update,
    }
}

#[tauri::command]
pub async fn get_settings(app: Shared<'_>) -> ApiResult<Settings> {
    blocking(&app, |a| {
        Ok(merged(a.session.vault_settings()?, *a.settings()))
    })
    .await
}

#[tauri::command]
pub async fn set_settings(app: Shared<'_>, patch: SettingsPatch) -> ApiResult<Settings> {
    blocking(&app, move |a| apply(a, &patch)).await
}

/// The vault checks its fields first, so a bad value changes nothing.
fn apply(a: &App, patch: &SettingsPatch) -> ApiResult<Settings> {
    let vault = a.session.set_vault_settings(patch)?;
    let mut current = a.settings();
    let mut next = *current;
    if let Some(on) = patch.launch_at_login {
        next.launch_at_login = on;
    }
    if let Some(on) = patch.auto_update {
        next.auto_update = on;
    }
    if next != *current {
        if next.launch_at_login != current.launch_at_login {
            a.login.set(next.launch_at_login, &a.exe)?;
        }
        next.save(&a.paths.settings)?;
        *current = next;
    }
    Ok(merged(vault, next))
}
