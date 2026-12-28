//! The Tauri commands: one per function of `Api` in `app/src/lib/api.ts`, with its name
//! in snake_case and its argument keys. Each rejects with an `ApiError`.
//!
//! Commands are async so none runs on the window's thread; work that can wait on Argon2,
//! a TPM, a dialog or a child process moves to a blocking thread.

pub mod account;
pub mod browser;
pub mod files;
pub mod generated;
pub mod items;
pub mod phone;
pub mod settings;
pub mod update;
pub mod vault;

use super::state::App;
use crate::error::{ApiError, ApiResult};
use serde::{Serialize, Serializer};
use std::sync::Arc;
use zeroize::Zeroizing;

pub type Shared<'a> = tauri::State<'a, Arc<App>>;

pub async fn blocking<T, F>(app: &Shared<'_>, work: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce(&App) -> ApiResult<T> + Send + 'static,
{
    let app = Arc::clone(app.inner());
    tauri::async_runtime::spawn_blocking(move || work(&app))
        .await
        .map_err(|_| ApiError::IO)?
}

/// A secret on its way to the page after an explicit reveal. Wiped once serialized.
pub struct Revealed(pub Zeroizing<String>);

impl Serialize for Revealed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}
