//! Updates: status, a check, and the install the person clicked.

use super::{blocking, Shared};
use crate::error::ApiResult;
use crate::updater::UpdateStatus;

#[tauri::command]
pub async fn update_status(app: Shared<'_>) -> ApiResult<UpdateStatus> {
    Ok(app.updater.status())
}

#[tauri::command]
pub async fn update_check(app: Shared<'_>) -> ApiResult<UpdateStatus> {
    blocking(&app, |a| Ok(a.updater.check())).await
}

#[tauri::command]
pub async fn update_install(app: Shared<'_>) -> ApiResult<()> {
    blocking(&app, |a| a.updater.install()).await
}
