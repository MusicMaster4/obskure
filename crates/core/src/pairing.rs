//! Paired browser extensions, stored in the payload.

use crate::sealed::Sealed;
use serde::Serialize;

pub(crate) const MAX_PAIRINGS: usize = 32;
pub(crate) const MAX_NAME: usize = 64;
/// The bridge hands out 32 hex characters; this leaves room without allowing junk.
pub(crate) const MAX_PAIRING_ID: usize = 64;

#[derive(Clone)]
pub(crate) struct Pairing {
    pub id: String,
    pub name: String,
    pub key: Sealed,
    pub created_at: u64,
    pub last_seen: Option<u64>,
}

/// What the app needs to build `Browser` in `app/src/lib/api.ts`; it adds `connected`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingSummary {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub last_seen: Option<u64>,
}

impl Pairing {
    pub(crate) fn summary(&self) -> PairingSummary {
        PairingSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            created_at: self.created_at,
            last_seen: self.last_seen,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_matches_api() {
        let summary = PairingSummary {
            id: "p1".into(),
            name: "Chrome".into(),
            created_at: 5,
            last_seen: None,
        };
        let json = serde_json::to_string(&summary).unwrap();
        assert_eq!(
            json,
            r#"{"id":"p1","name":"Chrome","createdAt":5,"lastSeen":null}"#
        );
    }
}
