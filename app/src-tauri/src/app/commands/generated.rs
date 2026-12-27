//! Recent passwords: every password the generator handed out, kept 30 days.

use super::{blocking, Revealed, Shared};
use crate::error::ApiResult;
use obskure_core::GeneratedEntry;

#[tauri::command]
pub async fn list_generated(app: Shared<'_>) -> ApiResult<Vec<GeneratedEntry>> {
    blocking(&app, |a| a.session.list_generated()).await
}

#[tauri::command]
pub async fn reveal_generated(app: Shared<'_>, id: String) -> ApiResult<Revealed> {
    blocking(&app, move |a| a.session.reveal_generated(&id).map(Revealed)).await
}

#[tauri::command]
pub async fn copy_generated(app: Shared<'_>, id: String) -> ApiResult<()> {
    blocking(&app, move |a| a.session.copy_generated(&id).map(drop)).await
}

#[tauri::command]
pub async fn clear_generated(app: Shared<'_>) -> ApiResult<()> {
    blocking(&app, |a| a.session.clear_generated()).await
}
