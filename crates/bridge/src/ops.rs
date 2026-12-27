//! What travels inside the session: requests `{i, op, ...}`, replies `{i, ok, ...}` and
//! pushes `{ev, ...}`.

use crate::json::to_secret_json;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// A password or code. Wiped on drop, never printed.
#[derive(Clone, Default)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl From<String> for Secret {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_bytes().ct_eq(other.0.as_bytes()).into()
    }
}

impl Eq for Secret {}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(Self::from)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyField {
    Username,
    Password,
    Otp,
}

/// A request from the extension. `url` always comes from the browser, never from the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Status,
    Match {
        url: String,
    },
    Fill {
        id: String,
        url: String,
    },
    Otp {
        id: String,
        url: String,
    },
    Check {
        url: String,
        username: String,
        password: Secret,
    },
    Save {
        url: String,
        title: String,
        username: String,
        password: Secret,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        /// Saved without asking. The app checks its own rules again.
        #[serde(default, skip_serializing_if = "is_false")]
        auto: bool,
    },
    /// Takes back an automatic save this connection made.
    Undo {
        id: String,
    },
    Generate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        symbols: Option<bool>,
        /// The page it is for: the app keeps the password for that host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    /// A password this connection generated without `url` is about to go into the page at
    /// `url`: the app keeps it for that host.
    Keep {
        url: String,
        password: Secret,
    },
    Emails {
        url: String,
    },
    Search {
        q: String,
    },
    Copy {
        id: String,
        field: CopyField,
    },
    Open {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    Lock,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Which op a request or reply belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpKind {
    Status,
    Match,
    Fill,
    Otp,
    Check,
    Save,
    Undo,
    Generate,
    Keep,
    Emails,
    Search,
    Copy,
    Open,
    Lock,
}

impl Request {
    pub fn kind(&self) -> OpKind {
        match self {
            Request::Status => OpKind::Status,
            Request::Match { .. } => OpKind::Match,
            Request::Fill { .. } => OpKind::Fill,
            Request::Otp { .. } => OpKind::Otp,
            Request::Check { .. } => OpKind::Check,
            Request::Save { .. } => OpKind::Save,
            Request::Undo { .. } => OpKind::Undo,
            Request::Generate { .. } => OpKind::Generate,
            Request::Keep { .. } => OpKind::Keep,
            Request::Emails { .. } => OpKind::Emails,
            Request::Search { .. } => OpKind::Search,
            Request::Copy { .. } => OpKind::Copy,
            Request::Open { .. } => OpKind::Open,
            Request::Lock => OpKind::Lock,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchItem {
    pub id: String,
    pub title: String,
    pub username: String,
    pub otp: bool,
    pub exact: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchItem {
    pub id: String,
    pub title: String,
    pub username: String,
    pub host: String,
    pub otp: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckAction {
    None,
    Save,
    Update,
}

/// The fields of a successful reply. Each variant answers the op of the same name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Reply {
    Status {
        version: String,
        ext: String,
        count: u32,
        autofill: bool,
    },
    Match {
        items: Vec<MatchItem>,
    },
    Fill {
        username: String,
        password: Secret,
        #[serde(skip_serializing_if = "Option::is_none")]
        otp: Option<Secret>,
    },
    Otp {
        code: Secret,
        remaining: u32,
    },
    Check {
        action: CheckAction,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        title: String,
        /// Save without asking.
        auto: bool,
    },
    Save {
        id: String,
    },
    Undo {},
    Generate {
        password: Secret,
    },
    Keep {},
    Emails {
        /// The address from Settings, or null.
        default: Option<String>,
        emails: Vec<String>,
    },
    Search {
        items: Vec<SearchItem>,
    },
    Copy {
        seconds: u32,
    },
    Open {},
    Lock {},
}

impl Reply {
    pub fn kind(&self) -> OpKind {
        match self {
            Reply::Status { .. } => OpKind::Status,
            Reply::Match { .. } => OpKind::Match,
            Reply::Fill { .. } => OpKind::Fill,
            Reply::Otp { .. } => OpKind::Otp,
            Reply::Check { .. } => OpKind::Check,
            Reply::Save { .. } => OpKind::Save,
            Reply::Undo {} => OpKind::Undo,
            Reply::Generate { .. } => OpKind::Generate,
            Reply::Keep {} => OpKind::Keep,
            Reply::Emails { .. } => OpKind::Emails,
            Reply::Search { .. } => OpKind::Search,
            Reply::Copy { .. } => OpKind::Copy,
            Reply::Open {} => OpKind::Open,
            Reply::Lock {} => OpKind::Lock,
        }
    }

    /// Parses the fields of a successful reply to an op of `kind`.
    pub fn parse(kind: OpKind, json: &[u8]) -> Option<Self> {
        fn as_<T: DeserializeOwned>(json: &[u8]) -> Option<T> {
            serde_json::from_slice(json).ok()
        }
        #[derive(Deserialize)]
        struct StatusR {
            version: String,
            ext: String,
            count: u32,
            autofill: bool,
        }
        #[derive(Deserialize)]
        struct MatchR {
            items: Vec<MatchItem>,
        }
        #[derive(Deserialize)]
        struct FillR {
            username: String,
            password: Secret,
            #[serde(default)]
            otp: Option<Secret>,
        }
        #[derive(Deserialize)]
        struct OtpR {
            code: Secret,
            remaining: u32,
        }
        #[derive(Deserialize)]
        struct CheckR {
            action: CheckAction,
            #[serde(default)]
            id: Option<String>,
            title: String,
            #[serde(default)]
            auto: bool,
        }
        #[derive(Deserialize)]
        struct EmailsR {
            default: Option<String>,
            emails: Vec<String>,
        }
        #[derive(Deserialize)]
        struct IdR {
            id: String,
        }
        #[derive(Deserialize)]
        struct PasswordR {
            password: Secret,
        }
        #[derive(Deserialize)]
        struct SearchR {
            items: Vec<SearchItem>,
        }
        #[derive(Deserialize)]
        struct CopyR {
            seconds: u32,
        }
        #[derive(Deserialize)]
        struct EmptyR {}

        Some(match kind {
            OpKind::Status => {
                let r: StatusR = as_(json)?;
                Reply::Status {
                    version: r.version,
                    ext: r.ext,
                    count: r.count,
                    autofill: r.autofill,
                }
            }
            OpKind::Match => Reply::Match {
                items: as_::<MatchR>(json)?.items,
            },
            OpKind::Fill => {
                let r: FillR = as_(json)?;
                Reply::Fill {
                    username: r.username,
                    password: r.password,
                    otp: r.otp,
                }
            }
            OpKind::Otp => {
                let r: OtpR = as_(json)?;
                Reply::Otp {
                    code: r.code,
                    remaining: r.remaining,
                }
            }
            OpKind::Check => {
                let r: CheckR = as_(json)?;
                Reply::Check {
                    action: r.action,
                    id: r.id,
                    title: r.title,
                    auto: r.auto,
                }
            }
            OpKind::Save => Reply::Save {
                id: as_::<IdR>(json)?.id,
            },
            OpKind::Undo => {
                as_::<EmptyR>(json)?;
                Reply::Undo {}
            }
            OpKind::Generate => Reply::Generate {
                password: as_::<PasswordR>(json)?.password,
            },
            OpKind::Keep => {
                as_::<EmptyR>(json)?;
                Reply::Keep {}
            }
            OpKind::Emails => {
                let r: EmailsR = as_(json)?;
                Reply::Emails {
                    default: r.default,
                    emails: r.emails,
                }
            }
            OpKind::Search => Reply::Search {
                items: as_::<SearchR>(json)?.items,
            },
            OpKind::Copy => Reply::Copy {
                seconds: as_::<CopyR>(json)?.seconds,
            },
            OpKind::Open => {
                as_::<EmptyR>(json)?;
                Reply::Open {}
            }
            OpKind::Lock => {
                as_::<EmptyR>(json)?;
                Reply::Lock {}
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    #[error("locked")]
    Locked,
    #[error("not_found")]
    NotFound,
    #[error("mismatch")]
    Mismatch,
    #[error("insecure")]
    Insecure,
    #[error("invalid")]
    Invalid,
    #[error("busy")]
    Busy,
}

/// Sent by the app without a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Push {
    /// The vault locked. The connection returns to `hello`.
    Locked,
    /// Items changed.
    Items,
    /// A new extension version is on disk.
    Update { ext: String },
}

#[derive(Serialize)]
struct RequestOut<'a> {
    i: u64,
    #[serde(flatten)]
    request: &'a Request,
}

#[derive(Serialize)]
struct ReplyOk<'a> {
    i: u64,
    ok: bool,
    #[serde(flatten)]
    reply: &'a Reply,
}

#[derive(Serialize)]
struct ReplyErr {
    i: u64,
    ok: bool,
    error: ErrorCode,
}

pub(crate) fn encode_request(i: u64, request: &Request) -> Zeroizing<Vec<u8>> {
    to_secret_json(&RequestOut { i, request }).expect("requests always serialize")
}

pub(crate) fn encode_reply(i: u64, reply: &Result<Reply, ErrorCode>) -> Zeroizing<Vec<u8>> {
    match reply {
        Ok(reply) => to_secret_json(&ReplyOk { i, ok: true, reply }),
        Err(error) => to_secret_json(&ReplyErr {
            i,
            ok: false,
            error: *error,
        }),
    }
    .expect("replies always serialize")
}

pub(crate) fn encode_push(push: &Push) -> Zeroizing<Vec<u8>> {
    to_secret_json(push).expect("pushes always serialize")
}

/// Just enough of an inner message to route it.
#[derive(Deserialize)]
pub(crate) struct Head {
    pub i: Option<u64>,
    pub ev: Option<serde::de::IgnoredAny>,
    pub ok: Option<bool>,
    pub error: Option<ErrorCode>,
}

pub(crate) fn head(json: &[u8]) -> Option<Head> {
    serde_json::from_slice(json).ok()
}

pub(crate) fn decode_request(json: &[u8]) -> Option<Request> {
    serde_json::from_slice(json).ok()
}

pub(crate) fn decode_push(json: &[u8]) -> Option<Push> {
    serde_json::from_slice(json).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn value(bytes: &[u8]) -> Value {
        serde_json::from_slice(bytes).unwrap()
    }

    #[test]
    fn request_shapes() {
        let r = Request::Copy {
            id: "a".into(),
            field: CopyField::Password,
        };
        assert_eq!(
            value(&encode_request(4, &r)),
            json!({"i": 4, "op": "copy", "id": "a", "field": "password"})
        );
        assert_eq!(
            &encode_request(1, &Request::Status)[..],
            br#"{"i":1,"op":"status"}"#
        );
        let g = Request::Generate {
            length: None,
            symbols: Some(true),
            url: None,
        };
        assert_eq!(
            value(&encode_request(2, &g)),
            json!({"i": 2, "op": "generate", "symbols": true})
        );
        let save = Request::Save {
            url: "u".into(),
            title: "t".into(),
            username: "me".into(),
            password: Secret::new("pw"),
            id: None,
            auto: true,
        };
        assert_eq!(
            value(&encode_request(3, &save)),
            json!({"i": 3, "op": "save", "url": "u", "title": "t", "username": "me", "password": "pw", "auto": true})
        );
        let plain = br#"{"i":4,"op":"save","url":"u","title":"t","username":"me","password":"pw"}"#;
        assert!(
            matches!(
                decode_request(plain),
                Some(Request::Save { auto: false, .. })
            ),
            "an older extension asks, as before"
        );
        assert_eq!(
            decode_request(br#"{"i":5,"op":"undo","id":"x"}"#),
            Some(Request::Undo { id: "x".into() })
        );
        assert_eq!(
            decode_request(br#"{"i":6,"op":"emails","url":"https://a.com/"}"#),
            Some(Request::Emails {
                url: "https://a.com/".into()
            })
        );
    }

    #[test]
    fn every_op_round_trips() {
        let all = [
            Request::Status,
            Request::Match {
                url: "https://a.com/".into(),
            },
            Request::Fill {
                id: "1".into(),
                url: "https://a.com/".into(),
            },
            Request::Otp {
                id: "1".into(),
                url: "https://a.com/".into(),
            },
            Request::Check {
                url: "u".into(),
                username: "me".into(),
                password: Secret::new("pw\"\\"),
            },
            Request::Save {
                url: "u".into(),
                title: "t".into(),
                username: "me".into(),
                password: Secret::new("pw"),
                id: Some("9".into()),
                auto: false,
            },
            Request::Save {
                url: "u".into(),
                title: "t".into(),
                username: "me".into(),
                password: Secret::new("pw"),
                id: None,
                auto: true,
            },
            Request::Undo { id: "9".into() },
            Request::Generate {
                length: Some(20),
                symbols: None,
                url: Some("https://a.com/signup".into()),
            },
            Request::Keep {
                url: "https://a.com/signup".into(),
                password: Secret::new("pw"),
            },
            Request::Emails {
                url: "https://a.com/".into(),
            },
            Request::Search { q: "".into() },
            Request::Copy {
                id: "1".into(),
                field: CopyField::Otp,
            },
            Request::Open { id: None },
            Request::Lock,
        ];
        for r in all {
            let bytes = encode_request(7, &r);
            assert_eq!(head(&bytes).unwrap().i, Some(7));
            assert_eq!(decode_request(&bytes).unwrap(), r);
        }
    }

    #[test]
    fn reply_shapes() {
        let fill = Reply::Fill {
            username: "me".into(),
            password: Secret::new("pw"),
            otp: None,
        };
        assert_eq!(
            value(&encode_reply(3, &Ok(fill))),
            json!({"i": 3, "ok": true, "username": "me", "password": "pw"})
        );
        assert_eq!(
            value(&encode_reply(3, &Ok(Reply::Lock {}))),
            json!({"i": 3, "ok": true})
        );
        assert_eq!(
            value(&encode_reply(5, &Err(ErrorCode::NotFound))),
            json!({"i": 5, "ok": false, "error": "not_found"})
        );
        let check = Reply::Check {
            action: CheckAction::Update,
            id: Some("x".into()),
            title: "T".into(),
            auto: true,
        };
        assert_eq!(
            value(&encode_reply(1, &Ok(check))),
            json!({"i": 1, "ok": true, "action": "update", "id": "x", "title": "T", "auto": true})
        );
        let emails = Reply::Emails {
            default: None,
            emails: vec!["a@b.c".into()],
        };
        assert_eq!(
            value(&encode_reply(2, &Ok(emails))),
            json!({"i": 2, "ok": true, "default": null, "emails": ["a@b.c"]})
        );
        assert_eq!(
            value(&encode_reply(3, &Ok(Reply::Undo {}))),
            json!({"i": 3, "ok": true})
        );
    }

    #[test]
    fn every_reply_round_trips() {
        let all = [
            Reply::Status {
                version: "0.1.0".into(),
                ext: "1.0.4".into(),
                count: 3,
                autofill: true,
            },
            Reply::Match {
                items: vec![MatchItem {
                    id: "1".into(),
                    title: "A".into(),
                    username: "u".into(),
                    otp: true,
                    exact: false,
                }],
            },
            Reply::Fill {
                username: "u".into(),
                password: Secret::new("p"),
                otp: Some(Secret::new("123456")),
            },
            Reply::Otp {
                code: Secret::new("123456"),
                remaining: 12,
            },
            Reply::Check {
                action: CheckAction::None,
                id: None,
                title: "".into(),
                auto: false,
            },
            Reply::Save { id: "1".into() },
            Reply::Undo {},
            Reply::Generate {
                password: Secret::new("xyz"),
            },
            Reply::Keep {},
            Reply::Emails {
                default: Some("me@home.example".into()),
                emails: vec!["a@b.c".into(), "d@e.f".into()],
            },
            Reply::Search {
                items: vec![SearchItem {
                    id: "1".into(),
                    title: "A".into(),
                    username: "u".into(),
                    host: "a.com".into(),
                    otp: false,
                }],
            },
            Reply::Copy { seconds: 30 },
            Reply::Open {},
            Reply::Lock {},
        ];
        for r in all {
            let bytes = encode_reply(9, &Ok(r.clone()));
            let h = head(&bytes).unwrap();
            assert_eq!((h.i, h.ok), (Some(9), Some(true)));
            assert_eq!(Reply::parse(r.kind(), &bytes).unwrap(), r);
        }
    }

    #[test]
    fn pushes() {
        assert_eq!(&encode_push(&Push::Locked)[..], br#"{"ev":"locked"}"#);
        assert_eq!(
            value(&encode_push(&Push::Update {
                ext: "1.1.0".into()
            })),
            json!({"ev": "update", "ext": "1.1.0"})
        );
        assert_eq!(decode_push(br#"{"ev":"items"}"#), Some(Push::Items));
        assert!(head(br#"{"ev":"items"}"#).unwrap().ev.is_some());
    }

    #[test]
    fn secrets_do_not_print() {
        let r = Request::Check {
            url: "u".into(),
            username: "me".into(),
            password: Secret::new("hunter2"),
        };
        assert!(!format!("{r:?}").contains("hunter2"));
    }

    #[test]
    fn bad_requests_are_refused() {
        assert!(decode_request(br#"{"i":1,"op":"fly"}"#).is_none());
        assert!(decode_request(br#"{"i":1,"op":"fill","id":"1"}"#).is_none());
        assert!(decode_request(br#"{"i":1,"op":"copy","id":"1","field":"notes"}"#).is_none());
        assert!(head(br#"{"i":-1}"#).is_none());
        assert!(head(br#"{"i":1.5}"#).is_none());
    }
}
