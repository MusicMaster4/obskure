//! The extension: its folder, Chrome's extensions page, pairing and paired browsers.

use super::{blocking, Shared};
use crate::error::{ApiError, ApiResult};
use crate::pipe::BrowserStatus;
use std::io::ErrorKind;

#[tauri::command]
pub async fn browser_status(app: Shared<'_>) -> ApiResult<BrowserStatus> {
    blocking(&app, |a| Ok(a.bridge.status())).await
}

#[tauri::command]
pub async fn open_extensions_page(app: Shared<'_>) -> ApiResult<()> {
    blocking(&app, |a| {
        a.desktop
            .open_extensions_page()
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => ApiError::NOT_FOUND,
                _ => ApiError::IO,
            })
    })
    .await
}

#[tauri::command]
pub async fn open_extension_folder(app: Shared<'_>) -> ApiResult<()> {
    blocking(&app, |a| {
        a.desktop
            .open_folder(&a.extension.path)
            .map_err(|_| ApiError::NOT_FOUND)
    })
    .await
}

#[tauri::command]
pub async fn copy_extension_path(app: Shared<'_>) -> ApiResult<()> {
    blocking(&app, |a| {
        let path = a.extension.path.to_string_lossy();
        a.session.clipboard().copy_plain(&path)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn answer_pairing(app: Shared<'_>, allow: bool) -> ApiResult<()> {
    blocking(&app, move |a| a.bridge.answer(allow)).await
}

#[tauri::command]
pub async fn forget_browser(app: Shared<'_>, id: String) -> ApiResult<()> {
    blocking(&app, move |a| a.bridge.forget(&id)).await
}
