//! The `ApiError` of `app/src/lib/api.ts`: `{ code, retryAt?, left? }`.
//!
//! Errors carry codes, counts and times only, never a secret or a path, so
//! they are safe to send to the page and to log.

use obskure_bridge::ops::ErrorCode as BridgeCode;
use obskure_core::Error as CoreError;
use serde::ser::{Serialize, SerializeStruct, Serializer};
use std::fmt;

/// The `ErrorCode` of `app/src/lib/api.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    WrongPassword,
    WrongCode,
    WrongRecoveryKey,
    WrongAnswer,
    Throttled,
    CodeRequired,
    Locked,
    Expired,
    WeakPassword,
    NotFound,
    Invalid,
    Corrupt,
    NoGh,
    Offline,
    BadSignature,
    Io,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiError {
    /// From the vault. Keeps the original so the extension gets its own code.
    Core(CoreError),
    App(Code),
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn code(&self) -> Code {
        match self {
            ApiError::App(code) => *code,
            ApiError::Core(e) => match e.code() {
                "wrong_password" => Code::WrongPassword,
                "wrong_code" => Code::WrongCode,
                "wrong_recovery_key" => Code::WrongRecoveryKey,
                "wrong_answer" => Code::WrongAnswer,
                "throttled" => Code::Throttled,
                "code_required" => Code::CodeRequired,
                "locked" => Code::Locked,
                "expired" => Code::Expired,
                "weak_password" => Code::WeakPassword,
                "not_found" => Code::NotFound,
                "corrupt" => Code::Corrupt,
                "bad_signature" => Code::BadSignature,
                "io" => Code::Io,
                _ => Code::Invalid,
            },
        }
    }

    /// The `error` of a failed extension request in `docs/PROTOCOL.md`.
    pub fn bridge(&self) -> BridgeCode {
        let code = match self {
            ApiError::Core(e) => e.bridge_code(),
            ApiError::App(Code::Locked | Code::CodeRequired | Code::Expired) => "locked",
            ApiError::App(Code::NotFound) => "not_found",
            ApiError::App(_) => "invalid",
        };
        match code {
            "locked" => BridgeCode::Locked,
            "not_found" => BridgeCode::NotFound,
            "mismatch" => BridgeCode::Mismatch,
            "insecure" => BridgeCode::Insecure,
            "busy" => BridgeCode::Busy,
            _ => BridgeCode::Invalid,
        }
    }

    /// Five wrong codes in a row: the open vault refuses everything until it is locked.
    pub fn spends_vault(&self) -> bool {
        matches!(
            self,
            ApiError::Core(CoreError::WrongCode { left: Some(0) } | CoreError::Locked)
        )
    }

    pub const LOCKED: ApiError = ApiError::App(Code::Locked);
    pub const EXPIRED: ApiError = ApiError::App(Code::Expired);
    pub const INVALID: ApiError = ApiError::App(Code::Invalid);
    pub const NOT_FOUND: ApiError = ApiError::App(Code::NotFound);
    pub const IO: ApiError = ApiError::App(Code::Io);
}

impl From<CoreError> for ApiError {
    fn from(e: CoreError) -> Self {
        ApiError::Core(e)
    }
}

impl From<std::io::Error> for ApiError {
    fn from(_: std::io::Error) -> Self {
        ApiError::IO
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Core(e) => write!(f, "{e}"),
            ApiError::App(code) => write!(f, "{code:?}"),
        }
    }
}

impl std::error::Error for ApiError {}

impl Serialize for ApiError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (retry_at, left) = match self {
            ApiError::Core(CoreError::Throttled { retry_at }) => (Some(*retry_at), None),
            ApiError::Core(CoreError::WrongCode { left }) => (None, *left),
            _ => (None, None),
        };
        let len = 1 + usize::from(retry_at.is_some()) + usize::from(left.is_some());
        let mut s = serializer.serialize_struct("ApiError", len)?;
        s.serialize_field("code", &self.code())?;
        if let Some(retry_at) = retry_at {
            s.serialize_field("retryAt", &retry_at)?;
        }
        if let Some(left) = left {
            s.serialize_field("left", &left)?;
        }
        s.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(e: ApiError) -> String {
        serde_json::to_string(&e).unwrap()
    }

    #[test]
    fn shapes_match_api() {
        assert_eq!(json(ApiError::App(Code::NoGh)), r#"{"code":"no_gh"}"#);
        assert_eq!(
            json(CoreError::Throttled { retry_at: 9 }.into()),
            r#"{"code":"throttled","retryAt":9}"#
        );
        assert_eq!(
            json(CoreError::WrongCode { left: Some(2) }.into()),
            r#"{"code":"wrong_code","left":2}"#
        );
        assert_eq!(
            json(CoreError::NeedsRecovery.into()),
            r#"{"code":"invalid"}"#
        );
        assert_eq!(json(CoreError::Device.into()), r#"{"code":"io"}"#);
        assert_eq!(json(CoreError::Corrupt.into()), r#"{"code":"corrupt"}"#);
    }

    #[test]
    fn bridge_codes() {
        assert_eq!(
            ApiError::from(CoreError::Mismatch).bridge(),
            BridgeCode::Mismatch
        );
        assert_eq!(
            ApiError::from(CoreError::Insecure).bridge(),
            BridgeCode::Insecure
        );
        assert_eq!(ApiError::LOCKED.bridge(), BridgeCode::Locked);
        assert_eq!(ApiError::NOT_FOUND.bridge(), BridgeCode::NotFound);
        assert_eq!(ApiError::IO.bridge(), BridgeCode::Invalid);
    }

    #[test]
    fn spent_vault() {
        assert!(ApiError::from(CoreError::WrongCode { left: Some(0) }).spends_vault());
        assert!(ApiError::from(CoreError::Locked).spends_vault());
        assert!(!ApiError::from(CoreError::WrongCode { left: Some(1) }).spends_vault());
        assert!(!ApiError::LOCKED.spends_vault());
    }
}
