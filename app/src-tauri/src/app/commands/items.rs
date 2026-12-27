//! Items, secrets, the clipboard, the generator and health.

use super::{blocking, Revealed, Shared};
use crate::error::{ApiError, ApiResult};
use obskure_core::{
    generate as make, CopyField, Generated, GeneratorOptions, Health, HistoryEntry, ItemInput,
    ItemSummary, Otp, RevealField,
};
use zeroize::Zeroizing;

#[tauri::command]
pub async fn list_items(app: Shared<'_>) -> ApiResult<Vec<ItemSummary>> {
    blocking(&app, |a| a.session.list_items()).await
}

#[tauri::command]
pub async fn reveal(app: Shared<'_>, id: String, field: RevealField) -> ApiResult<Revealed> {
    blocking(&app, move |a| a.session.reveal(&id, field).map(Revealed)).await
}

#[tauri::command]
pub async fn reveal_history(app: Shared<'_>, id: String) -> ApiResult<Vec<HistoryEntry>> {
    blocking(&app, move |a| a.session.reveal_history(&id)).await
}

#[tauri::command]
pub async fn otp(app: Shared<'_>, id: String) -> ApiResult<Otp> {
    blocking(&app, move |a| a.session.otp(&id)).await
}

#[tauri::command]
pub async fn copy(app: Shared<'_>, id: String, field: CopyField) -> ApiResult<()> {
    blocking(&app, move |a| a.session.copy(&id, field).map(drop)).await
}

#[tauri::command]
pub async fn copy_text(app: Shared<'_>, value: String) -> ApiResult<()> {
    let value = Zeroizing::new(value);
    blocking(&app, move |a| a.session.copy_text(&value)).await
}

#[tauri::command]
pub async fn save_item(app: Shared<'_>, item: ItemInput) -> ApiResult<ItemSummary> {
    blocking(&app, move |a| a.session.save_item(item)).await
}

#[tauri::command]
pub async fn delete_item(app: Shared<'_>, id: String) -> ApiResult<()> {
    blocking(&app, move |a| a.session.delete_item(&id)).await
}

#[tauri::command]
pub async fn restore_item(app: Shared<'_>, id: String) -> ApiResult<()> {
    blocking(&app, move |a| a.session.restore_item(&id)).await
}

#[tauri::command]
pub async fn purge_item(app: Shared<'_>, id: String) -> ApiResult<()> {
    blocking(&app, move |a| a.session.purge_item(&id)).await
}

/// Opens the item's first address in the default browser, if it is a web address.
#[tauri::command]
pub async fn open_site(app: Shared<'_>, id: String) -> ApiResult<()> {
    blocking(&app, move |a| {
        let url = a.session.item_url(&id)?;
        if !crate::shell::web_address(&url) {
            return Err(ApiError::INVALID);
        }
        a.desktop.open_url(&url).map_err(|_| ApiError::IO)
    })
    .await
}

/// Works in every phase: onboarding suggests a master password with it.
#[tauri::command]
pub async fn generate(app: Shared<'_>, options: GeneratorOptions) -> ApiResult<Generated> {
    blocking(&app, move |_| make(&options).map_err(ApiError::from)).await
}

#[tauri::command]
pub async fn health(app: Shared<'_>) -> ApiResult<Health> {
    blocking(&app, |a| a.session.health()).await
}
