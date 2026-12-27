//! Import from a browser's CSV export, and the encrypted backup copy.

use super::{blocking, Shared};
use crate::app::window;
use crate::desktop::Filter;
use crate::error::{ApiError, ApiResult};
use obskure_core::ImportPreview;
use serde::Serialize;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use tauri::Manager;
use zeroize::Zeroizing;

const CSV: Filter = Filter {
    name: "Passwords (CSV)",
    extensions: &["csv"],
};
/// The core refuses anything larger; one byte more lets it say so.
const MAX_CSV: u64 = 16 * 1024 * 1024 + 1;

#[derive(Serialize)]
pub struct Added {
    added: usize,
}

/// The file holds passwords in clear, so the copy in memory wipes itself.
fn read_csv(path: &Path) -> ApiResult<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::new());
    File::open(path)?.take(MAX_CSV).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[tauri::command]
pub async fn import_pick(app: Shared<'_>) -> ApiResult<Option<ImportPreview>> {
    blocking(&app, |a| {
        if !a.session.is_unlocked() {
            return Err(ApiError::LOCKED);
        }
        let owner = a.handle.get_webview_window(window::LABEL);
        let Some(path) = a.desktop.pick_file(owner.as_ref(), "Import passwords", CSV) else {
            return Ok(None);
        };
        let bytes = read_csv(&path)?;
        a.session.import_prepare(&bytes, path).map(Some)
    })
    .await
}

/// Adds the previewed rows. With `delete_file`, a file that cannot be deleted is an
/// error, so nobody believes their passwords are gone from disk when they are not.
#[tauri::command]
pub async fn import_commit(app: Shared<'_>, delete_file: bool) -> ApiResult<Added> {
    blocking(&app, move |a| {
        let (added, file) = a.session.import_commit()?;
        if delete_file {
            std::fs::remove_file(&file)?;
        }
        Ok(Added { added })
    })
    .await
}

#[tauri::command]
pub async fn export_backup(app: Shared<'_>) -> ApiResult<bool> {
    blocking(&app, |a| {
        if !a.session.is_unlocked() {
            return Err(ApiError::LOCKED);
        }
        let owner = a.handle.get_webview_window(window::LABEL);
        let filter = super::vault::VAULT_FILTER;
        let Some(dest) = a.desktop.save_file(
            owner.as_ref(),
            "Save encrypted copy",
            "Obskure backup.obsk",
            filter,
        ) else {
            return Ok(false);
        };
        a.session.export_copy(&dest)?;
        Ok(true)
    })
    .await
}
