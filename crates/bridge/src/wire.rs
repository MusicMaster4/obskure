//! Frames exchanged before the session, and the session envelope `{t:"m", d}`.
//!
//! Binary values are standard base64 with padding. Unknown fields are ignored.

use crate::b64;
use crate::crypto::{Mac32, Nonce, PublicKeyBytes};
use serde::{Deserialize, Serialize};

/// The first frame the host writes to the pipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostHeader {
    pub host: u32,
    pub browser: String,
    pub origin: String,
}

/// From the extension to the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ExtFrame {
    Hello {
        v: u32,
        ext: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(with = "b64::fixed")]
        nonce: Nonce,
    },
    Open,
    Pair {
        #[serde(with = "b64::fixed")]
        commit: [u8; 32],
    },
    PairOpen {
        #[serde(rename = "pub", with = "b64::fixed")]
        public: PublicKeyBytes,
        #[serde(with = "b64::fixed")]
        nonce: Nonce,
    },
    Proof {
        #[serde(with = "b64::fixed")]
        mac: Mac32,
    },
    M {
        #[serde(with = "b64::bytes")]
        d: Vec<u8>,
    },
}

/// From the app (or, for `offline`, the host) to the extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum AppFrame {
    Locked {
        app: String,
        ext: String,
    },
    Ready,
    Unpaired {
        app: String,
        ext: String,
    },
    PairKey {
        #[serde(rename = "pub", with = "b64::fixed")]
        public: PublicKeyBytes,
        #[serde(with = "b64::fixed")]
        nonce: Nonce,
    },
    Paired {
        id: String,
    },
    Denied,
    Challenge {
        #[serde(with = "b64::fixed")]
        nonce: Nonce,
        #[serde(with = "b64::fixed")]
        mac: Mac32,
    },
    Session,
    M {
        #[serde(with = "b64::bytes")]
        d: Vec<u8>,
    },
    Offline,
    /// The owner is quitting the app: stay away until they click something of ours.
    Quit,
}

impl ExtFrame {
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("frames always serialize")
    }

    pub fn from_json(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}

impl AppFrame {
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("frames always serialize")
    }

    pub fn from_json(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}

impl HostHeader {
    pub fn new(browser: impl Into<String>) -> Self {
        Self {
            host: 1,
            browser: browser.into(),
            origin: crate::EXTENSION_ORIGIN.to_owned(),
        }
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("frames always serialize")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shapes_match_the_protocol() {
        let hello = ExtFrame::Hello {
            v: 1,
            ext: "1.0.4".into(),
            id: None,
            nonce: [0u8; 32],
        };
        let v: serde_json::Value = serde_json::from_slice(&hello.to_json()).unwrap();
        assert_eq!(
            v,
            json!({"t": "hello", "v": 1, "ext": "1.0.4", "nonce": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="})
        );

        let open = ExtFrame::PairOpen {
            public: [4u8; 65],
            nonce: [1u8; 32],
        };
        let v: serde_json::Value = serde_json::from_slice(&open.to_json()).unwrap();
        assert_eq!(v["t"], "pair_open");
        assert!(v["pub"].is_string());

        assert_eq!(AppFrame::Ready.to_json(), br#"{"t":"ready"}"#);
        assert_eq!(AppFrame::Offline.to_json(), br#"{"t":"offline"}"#);
        assert_eq!(AppFrame::Quit.to_json(), br#"{"t":"quit"}"#);
        assert_eq!(
            HostHeader::new("chrome").to_json(),
            br#"{"host":1,"browser":"chrome","origin":"chrome-extension://hjeamaeppfbienbpfalmjlajogcadadp/"}"#
        );
    }

    #[test]
    fn malformed_frames_are_refused() {
        for bad in [
            &br#"{"t":"hello","v":1,"ext":"1","nonce":"AAAA"}"#[..],
            br#"{"t":"hello","v":1,"ext":"1"}"#,
            br#"{"t":"hello","v":"1","ext":"1","nonce":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}"#,
            br#"{"t":"nope"}"#,
            br#"{"v":1}"#,
            br#"[]"#,
            br#"{"t":"m","d":"!!"}"#,
            br#"{"t":"proof","mac":null}"#,
            b"",
            b"\xff\xfe",
        ] {
            assert!(ExtFrame::from_json(bad).is_none(), "{}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let f = ExtFrame::from_json(br#"{"t":"open","extra":true}"#).unwrap();
        assert_eq!(f, ExtFrame::Open);
    }
}
