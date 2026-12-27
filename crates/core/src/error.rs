use serde::ser::{Serialize, SerializeStruct, Serializer};
use std::io;

/// Everything that can go wrong in the core.
///
/// Variants only carry counts, times and fixed labels, never a secret, a path
/// or user content, so they are safe to log and to send to the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("wrong password")]
    WrongPassword,
    /// `left` is the number of attempts before going back a step, when there is a limit.
    #[error("wrong code")]
    WrongCode { left: Option<u8> },
    /// The recovery slot cannot tell a wrong password from a wrong recovery key.
    #[error("wrong password or recovery key")]
    WrongRecoveryKey,
    #[error("wrong answer")]
    WrongAnswer,
    /// Epoch ms before which no password is checked.
    #[error("too many attempts")]
    Throttled { retry_at: u64 },
    #[error("authenticator code required")]
    CodeRequired,
    #[error("vault is locked")]
    Locked,
    #[error("expired")]
    Expired,
    #[error("password is too weak")]
    WeakPassword,
    #[error("not found")]
    NotFound,
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("vault file is damaged")]
    Corrupt,
    /// The device slot was sealed on another computer: only the recovery key opens it.
    #[error("vault belongs to another computer")]
    NeedsRecovery,
    #[error("device key failed")]
    Device,
    #[error("address does not match")]
    Mismatch,
    #[error("address is not secure")]
    Insecure,
    /// The app's own saving rules do not allow saving without asking right now.
    #[error("needs asking")]
    Busy,
    #[error("bad signature")]
    BadSignature,
    #[error("file system error: {0}")]
    Io(io::ErrorKind),
    #[error("random number generator failed")]
    Random,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    /// The `ErrorCode` of `app/src/lib/api.ts`.
    pub fn code(&self) -> &'static str {
        match self {
            Error::WrongPassword => "wrong_password",
            Error::WrongCode { .. } => "wrong_code",
            Error::WrongRecoveryKey => "wrong_recovery_key",
            Error::WrongAnswer => "wrong_answer",
            Error::Throttled { .. } => "throttled",
            Error::CodeRequired => "code_required",
            Error::Locked => "locked",
            Error::Expired => "expired",
            Error::WeakPassword => "weak_password",
            Error::NotFound => "not_found",
            Error::Corrupt => "corrupt",
            Error::BadSignature => "bad_signature",
            Error::Io(_) | Error::Device | Error::Random => "io",
            Error::Invalid(_)
            | Error::NeedsRecovery
            | Error::Mismatch
            | Error::Insecure
            | Error::Busy => "invalid",
        }
    }

    /// The `error` of a failed extension request in `docs/PROTOCOL.md`.
    pub fn bridge_code(&self) -> &'static str {
        match self {
            Error::Locked | Error::CodeRequired | Error::Expired => "locked",
            Error::NotFound => "not_found",
            Error::Mismatch => "mismatch",
            Error::Insecure => "insecure",
            Error::Throttled { .. } | Error::Busy => "busy",
            _ => "invalid",
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e.kind())
    }
}

/// Serializes as the `ApiError` of `app/src/lib/api.ts`: `{ code, retryAt?, left? }`.
impl Serialize for Error {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let retry_at = match self {
            Error::Throttled { retry_at } => Some(*retry_at),
            _ => None,
        };
        let left = match self {
            Error::WrongCode { left } => *left,
            _ => None,
        };
        let len = 1 + usize::from(retry_at.is_some()) + usize::from(left.is_some());
        let mut s = serializer.serialize_struct("ApiError", len)?;
        s.serialize_field("code", self.code())?;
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

    #[test]
    fn serializes_as_api_error() {
        let json = |e: Error| serde_json::to_string(&e).unwrap();
        assert_eq!(json(Error::WrongPassword), r#"{"code":"wrong_password"}"#);
        assert_eq!(
            json(Error::Throttled { retry_at: 42 }),
            r#"{"code":"throttled","retryAt":42}"#
        );
        assert_eq!(
            json(Error::WrongCode { left: Some(3) }),
            r#"{"code":"wrong_code","left":3}"#
        );
        assert_eq!(
            json(Error::WrongCode { left: None }),
            r#"{"code":"wrong_code"}"#
        );
        assert_eq!(json(Error::Io(io::ErrorKind::NotFound)), r#"{"code":"io"}"#);
    }

    #[test]
    fn bridge_codes_follow_protocol() {
        assert_eq!(Error::Mismatch.bridge_code(), "mismatch");
        assert_eq!(Error::Insecure.bridge_code(), "insecure");
        assert_eq!(Error::CodeRequired.bridge_code(), "locked");
        assert_eq!(Error::Corrupt.bridge_code(), "invalid");
        assert_eq!(Error::Busy.bridge_code(), "busy");
        assert_eq!(Error::Busy.code(), "invalid");
    }
}
