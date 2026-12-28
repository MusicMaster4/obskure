//! Answers to the extension's requests. Every address check happens in the vault,
//! against the item's own addresses; the extension's word is never taken for it.

use super::saves::Saves;
use super::PipeHost;
use crate::error::{ApiError, ApiResult};
use crate::session::Session;
use obskure_bridge::ops::{
    CheckAction as WireCheck, CopyField as WireCopy, ErrorCode, MatchItem, Reply, Request,
    SearchItem, Secret,
};
use obskure_core::{CheckAction, CopyField};

const MAX_ID: usize = 64;

pub(crate) struct Context<'a> {
    pub session: &'a Session,
    pub host: &'a dyn PipeHost,
    pub version: &'a str,
    pub ext_on_disk: &'a str,
}

/// `saves` holds what this connection may still come back to, see there.
pub(crate) fn handle(
    cx: &Context<'_>,
    saves: &mut Saves,
    request: Request,
) -> Result<Reply, ErrorCode> {
    answer(cx, saves, request).map_err(|e| e.bridge())
}

fn answer(cx: &Context<'_>, saves: &mut Saves, request: Request) -> ApiResult<Reply> {
    let session = cx.session;
    match request {
        Request::Status => session.with_vault(|v, _| {
            Ok(Reply::Status {
                version: cx.version.to_owned(),
                ext: cx.ext_on_disk.to_owned(),
                count: u32::try_from(v.count()).unwrap_or(u32::MAX),
                autofill: v.autofill(),
            })
        }),
        Request::Match { url } => session.with_vault(|v, _| {
            let items = v
                .matches(&url)?
                .into_iter()
                .map(|m| MatchItem {
                    id: m.id,
                    title: m.title,
                    username: m.username,
                    otp: m.otp,
                    exact: m.exact,
                })
                .collect();
            Ok(Reply::Match { items })
        }),
        Request::Fill { id, url } => {
            let fill = session.fill(&id, &url)?;
            Ok(Reply::Fill {
                username: fill.username.clone(),
                password: Secret::new(fill.password()),
                otp: fill.otp.clone().map(Secret::new),
            })
        }
        Request::Otp { id, url } => {
            let otp = session.otp_for(&id, &url)?;
            let left_ms = otp.expires_at.saturating_sub(session.env().now());
            Ok(Reply::Otp {
                code: Secret::new(otp.code),
                remaining: u32::try_from(left_ms.div_ceil(1000)).unwrap_or(u32::MAX),
            })
        }
        Request::Check {
            url,
            username,
            password,
        } => {
            let found = session.check_login(&url, &username, password.expose())?;
            Ok(Reply::Check {
                action: match found.action {
                    CheckAction::None => WireCheck::None,
                    CheckAction::Save => WireCheck::Save,
                    CheckAction::Update => WireCheck::Update,
                },
                id: found.id,
                title: found.title,
                auto: found.auto,
            })
        }
        Request::Save {
            url,
            title,
            username,
            password,
            id,
            auto,
        } => {
            let saved = session.save_login(
                &url,
                &title,
                &username,
                password.expose(),
                id.as_deref(),
                auto,
            )?;
            if let Some(undo) = saved.undo {
                saves.add(undo);
            }
            Ok(Reply::Save { id: saved.id })
        }
        Request::Undo { id } => {
            let undo = saves.take(&id).ok_or(ApiError::INVALID)?;
            session.undo(&undo)?;
            Ok(Reply::Undo {})
        }
        Request::Generate {
            length,
            symbols,
            url,
        } => {
            let generated = session.generate_for_page(url.as_deref(), length, symbols)?;
            let password = Secret::new(generated.value());
            if url.is_none() {
                saves.add_made(password.clone());
            }
            Ok(Reply::Generate { password })
        }
        Request::Keep { url, password } => {
            // Only what we generated: the recent passwords also decide what is saved
            // without asking.
            if !saves.take_made(&password) {
                return Err(ApiError::INVALID);
            }
            session.keep_generated(&url, password.expose())?;
            Ok(Reply::Keep {})
        }
        Request::Emails { url } => {
            let found = session.emails(&url)?;
            Ok(Reply::Emails {
                default: found.default,
                emails: found.emails,
            })
        }
        Request::Search { q } => session.with_vault(|v, _| {
            let items = v
                .search(&q)?
                .into_iter()
                .map(|h| SearchItem {
                    id: h.id,
                    title: h.title,
                    username: h.username,
                    host: h.host,
                    otp: h.otp,
                })
                .collect();
            Ok(Reply::Search { items })
        }),
        Request::Copy { id, field } => {
            let field = match field {
                WireCopy::Username => CopyField::Username,
                WireCopy::Password => CopyField::Password,
                WireCopy::Otp => CopyField::Otp,
            };
            let seconds = session.copy_for_browser(&id, field)?;
            Ok(Reply::Copy { seconds })
        }
        Request::Open { id } => {
            if id
                .as_ref()
                .is_some_and(|id| id.is_empty() || id.len() > MAX_ID)
            {
                return Err(ApiError::INVALID);
            }
            cx.host.show(id.as_deref());
            Ok(Reply::Open {})
        }
        Request::Lock => {
            session.lock_now();
            Ok(Reply::Lock {})
        }
    }
}
