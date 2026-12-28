use super::{blocking, Revealed, Shared};
use crate::error::{ApiError, ApiResult};
use serde::Serialize;
use zeroize::Zeroizing;

#[derive(Serialize)]
pub struct Link {
    qr: Vec<Revealed>,
}

#[tauri::command]
pub async fn link_phone(app: Shared<'_>, password: String, code: String) -> ApiResult<Link> {
    let (password, code) = (Zeroizing::new(password), Zeroizing::new(code));
    blocking(&app, move |a| {
        let (address, token) = a.session.link_phone(&password, &code)?;
        let mut payload = Zeroizing::new(format!("OBSKURE:LINK:1:{address}:"));
        payload.push_str(&token);
        let rows = crate::qr::rows(&payload).ok_or(ApiError::INVALID)?;
        Ok(Link {
            qr: rows.into_iter().map(Revealed).collect(),
        })
    })
    .await
}

#[tauri::command]
pub async fn unlink_phone(app: Shared<'_>, cancel_only: Option<bool>) -> ApiResult<()> {
    blocking(&app, move |a| {
        if cancel_only == Some(true) {
            a.session.phone.cancel_invite();
            return Ok(());
        }
        if !a.session.is_unlocked() {
            return Err(ApiError::LOCKED);
        }
        a.session.phone.forget()?;
        a.session.publish();
        Ok(())
    })
    .await
}
