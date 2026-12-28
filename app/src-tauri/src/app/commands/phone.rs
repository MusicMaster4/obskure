use super::{blocking, Shared};
use crate::error::{ApiError, ApiResult};
use obskure_core::RecoveryGroups;
use serde::Serialize;
use zeroize::Zeroizing;

#[derive(Serialize)]
pub struct Link {
    address: std::net::Ipv4Addr,
    groups: RecoveryGroups,
}

#[tauri::command]
pub async fn link_phone(app: Shared<'_>, password: String, code: String) -> ApiResult<Link> {
    let (password, code) = (Zeroizing::new(password), Zeroizing::new(code));
    blocking(&app, move |a| {
        let (address, groups) = a.session.link_phone(&password, &code)?;
        Ok(Link { address, groups })
    })
    .await
}

#[tauri::command]
pub async fn unlink_phone(app: Shared<'_>) -> ApiResult<()> {
    blocking(&app, |a| {
        if !a.session.is_unlocked() {
            return Err(ApiError::LOCKED);
        }
        a.session.phone.forget()?;
        a.session.publish();
        Ok(())
    })
    .await
}
